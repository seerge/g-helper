//! `app/Pawn/PawnIOWrapper.cs` covers Execute, LoadModule and connection result
//! classification. `CpuInfo.cs` covers DetectAMD, Load, IsSupportedUV,
//! IsSupportedUViGPU and the default values.
//! Inputs are caller-provided observations. Module loading only describes conditions and requests.

pub const LOAD_CONTROL_CODE: u32 = 0xA1B2_2084;
pub const EXECUTE_CONTROL_CODE: u32 = 0xA1B2_2104;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExecuteRequest {
    pub control_code: u32,
    pub input: Vec<u8>,
    pub output_bytes: usize,
}

pub fn load_payload(connected: bool, module_bytes: &[u8]) -> Option<&[u8]> {
    (connected && !module_bytes.is_empty()).then_some(module_bytes)
}

pub fn execute_request(name: &str, words: &[u64], output_words: usize) -> Option<ExecuteRequest> {
    let input_len = words.len().checked_mul(8)?.checked_add(32)?;
    let output_bytes = output_words.checked_mul(8)?;
    u32::try_from(input_len).ok()?;
    u32::try_from(output_bytes).ok()?;
    let mut input = Vec::new();
    input.try_reserve_exact(input_len).ok()?;
    input.resize(32, 0);
    for (slot, ch) in input[..31].iter_mut().zip(name.encode_utf16()) {
        *slot = u8::try_from(ch).ok().filter(u8::is_ascii).unwrap_or(b'?');
    }
    for word in words {
        input.extend(word.to_le_bytes());
    }
    Some(ExecuteRequest {
        control_code: EXECUTE_CONTROL_CODE,
        input,
        output_bytes,
    })
}

pub(super) fn fixed_request(name: &str, words: &[u64], output_words: usize) -> ExecuteRequest {
    execute_request(name, words, output_words).expect("fixed PawnIO request")
}

/// Copy the available portion of a successful response. Uncovered bytes retain their original output values.
/// response must contain the bytes actually available in the returned buffer.
pub fn copy_execute_output(ok: bool, returned: usize, response: &[u8], output: &mut [u64]) {
    if !ok {
        return;
    }
    for (word, part) in output
        .iter_mut()
        .zip(response[..returned.min(response.len())].chunks(8))
    {
        let mut bytes = word.to_le_bytes();
        bytes[..part.len()].copy_from_slice(part);
        *word = u64::from_le_bytes(bytes);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConnectResult {
    Ok,
    NotInstalled,
    AccessDenied,
    OtherError,
}

impl ConnectResult {
    pub fn from_open_failure(error: u32) -> Self {
        match error {
            2 | 3 => Self::NotInstalled,
            5 => Self::AccessDenied,
            _ => Self::OtherError,
        }
    }

    pub fn is_pawn_installed(self) -> bool {
        self != Self::NotInstalled
    }
}

pub fn detect_amd(x64: bool, cpuid_supported: bool, ebx: u32, ecx: u32, edx: u32) -> bool {
    x64 && cpuid_supported
        && ebx.to_le_bytes() == *b"Auth"
        && edx.to_le_bytes() == *b"enti"
        && ecx.to_le_bytes() == *b"cAMD"
}

pub fn cpu_identity<'a, 'b>(name: Option<&'a str>, caption: Option<&'b str>) -> (&'a str, &'b str) {
    (name.unwrap_or("").trim(), caption.unwrap_or("").trim())
}

pub fn supports_cpu_uv(name: &str) -> bool {
    [
        "RYZEN AI MAX",
        "Ryzen AI 9",
        "Ryzen 9",
        "4900H",
        "4800H",
        "4600H",
    ]
    .iter()
    .any(|pattern| name.contains(pattern))
}

pub fn supports_igpu_uv(name: &str) -> bool {
    name.contains("6900H")
}

/// Fields correspond to min_uv, max_uv, min_igpu_uv, max_igpu_uv, min_temp and max_temp.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CpuTuningLimits {
    pub min_cpu_uv: i32,
    pub max_cpu_uv: i32,
    pub min_igpu_uv: i32,
    pub max_igpu_uv: i32,
    pub min_temp: i32,
    pub default_temp: i32,
}

impl CpuTuningLimits {
    pub fn from_overrides(overrides: [Option<i32>; 6]) -> Self {
        let [min_uv, max_uv, min_igpu, max_igpu, min_temp, max_temp] = overrides;
        Self {
            min_cpu_uv: min_uv.unwrap_or(-40),
            max_cpu_uv: max_uv.unwrap_or(0),
            min_igpu_uv: min_igpu.unwrap_or(-30),
            max_igpu_uv: max_igpu.unwrap_or(0),
            min_temp: min_temp.unwrap_or(75),
            default_temp: max_temp.unwrap_or(96),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn execute_layout_and_partial_copy() {
        let request = execute_request("ioctl_read_msr", &[0x611], 1).unwrap();
        assert_eq!(request.control_code, 0xA1B2_2104);
        assert_eq!(request.output_bytes, 8);
        assert_eq!(execute_request("x", &[], usize::MAX), None);
        assert_eq!(execute_request("x", &[], u32::MAX as usize / 8 + 1), None);
        assert_eq!(
            request.input,
            b"ioctl_read_msr\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\x11\x06\0\0\0\0\0\0"
        );
        let truncated = execute_request("é12345678901234567890123456789012345", &[], 0).unwrap();
        assert_eq!(truncated.input, b"?123456789012345678901234567890\0");
        let mut out = [0xAABB_CCDD_EEFF_0000, 12];
        copy_execute_output(false, 2, &[1, 2, 3], &mut out);
        assert_eq!(out, [0xAABB_CCDD_EEFF_0000, 12]);
        copy_execute_output(true, 2, &[1, 2, 3], &mut out);
        assert_eq!(out, [0xAABB_CCDD_EEFF_0201, 12]);
        assert_eq!(load_payload(false, &[1]), None);
        assert_eq!(load_payload(true, &[]), None);
        assert_eq!(load_payload(true, &[1]), Some(&[1][..]));
    }

    #[test]
    fn cpu_identity_features_and_connection_fallback() {
        let (b, c, d) = (0x6874_7541, 0x444D_4163, 0x6974_6E65);
        assert!(detect_amd(true, true, b, c, d));
        assert!(!detect_amd(true, true, b, d, c));
        assert!(!detect_amd(false, true, b, c, d));
        assert_eq!(cpu_identity(None, Some(" AMD \t")), ("", "AMD"));
        assert!(supports_cpu_uv("AMD Ryzen AI 9 HX"));
        assert!(!supports_cpu_uv("AMD RYZEN 9"));
        assert!(supports_igpu_uv("AMD Ryzen 7 6900HX"));
        assert_eq!(
            CpuTuningLimits::from_overrides([None, None, None, Some(4), None, None]),
            CpuTuningLimits {
                min_cpu_uv: -40,
                max_cpu_uv: 0,
                min_igpu_uv: -30,
                max_igpu_uv: 4,
                min_temp: 75,
                default_temp: 96
            }
        );
        assert!(!ConnectResult::from_open_failure(3).is_pawn_installed());
        assert_eq!(
            ConnectResult::from_open_failure(5),
            ConnectResult::AccessDenied
        );
        assert!(ConnectResult::from_open_failure(6).is_pawn_installed());
    }
}
