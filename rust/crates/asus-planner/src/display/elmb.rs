//! `app/Display/ScreenELMB.cs` 的 IntelAux、NvAux、FindPanelIntel、
//! FindPanelNvidia 和 Aux 参数与回退顺序。调用方提供枚举和探测结果。

pub const DPCD_STATE: u32 = 0x44c;
pub const NVIDIA_QUERY_ID: u32 = 0x8eb5_6969;
pub const NVIDIA_CALL_FLAGS: u32 = 0;

pub fn is_elmb_model(model: &asus_model::ModelIdentity) -> bool {
    model.contains_model("G835LXG") || model.contains_model("G835LWG")
}

pub fn intel_init_args() -> [u8; 36] {
    let mut bytes = [0; 36];
    bytes[0..4].copy_from_slice(&36u32.to_le_bytes());
    bytes[8..12].copy_from_slice(&0x10001u32.to_le_bytes());
    bytes
}

pub fn intel_aux_args(value: i32) -> [u8; 176] {
    let read = value < 0;
    let mut bytes = [0; 176];
    bytes[0..4].copy_from_slice(&176u32.to_le_bytes());
    bytes[8..12].copy_from_slice(&(if read { 1u32 } else { 2 }).to_le_bytes());
    bytes[12..16].copy_from_slice(&1u32.to_le_bytes());
    bytes[16..20].copy_from_slice(&DPCD_STATE.to_le_bytes());
    bytes[36..40].copy_from_slice(&1u32.to_le_bytes());
    bytes[40] = if read { 0 } else { value as u8 };
    bytes
}

pub fn nvidia_aux_args(display_id: u32, value: i32) -> [u8; 0x70] {
    let read = value < 0;
    let mut bytes = [0; 0x70];
    bytes[0..4].copy_from_slice(&0x30070u32.to_le_bytes());
    bytes[4..8].copy_from_slice(&display_id.to_le_bytes());
    bytes[8..12].copy_from_slice(&u32::from(read).to_le_bytes());
    bytes[12..16].copy_from_slice(&DPCD_STATE.to_le_bytes());
    bytes[16] = if read { 0 } else { value as u8 };
    bytes[32..36].copy_from_slice(&4u32.to_le_bytes());
    bytes
}

pub fn aux_result(status: i32, data: u8) -> i32 {
    if status == 0 { i32::from(data) } else { -1 }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Panel {
    Intel {
        output_index: usize,
    },
    Nvidia {
        display_index: usize,
        display_id: u32,
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Discovery {
    Uninitialized,
    Initialized(Option<Panel>),
}

/// Observations are in upstream enumeration order. An unavailable backend is
/// represented by an empty slice. Discovery is attempted once, including failure.
pub fn select_panel(
    supported: bool,
    prior: Discovery,
    intel_reads: &[i32],
    nvidia_reads: &[(u32, i32)],
) -> (Discovery, Option<Panel>) {
    if !supported {
        return (prior, None);
    }
    if let Discovery::Initialized(panel) = prior {
        return (prior, panel);
    }
    let panel = intel_reads
        .iter()
        .position(|&value| value >= 0)
        .map(|output_index| Panel::Intel { output_index })
        .or_else(|| {
            nvidia_reads
                .iter()
                .enumerate()
                .find(|(_, (_, value))| *value >= 0)
                .map(|(display_index, &(display_id, _))| Panel::Nvidia {
                    display_index,
                    display_id,
                })
        });
    (Discovery::Initialized(panel), panel)
}
