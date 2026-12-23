//! `app/USB/AsusHid.cs` 的设备筛选、优先选择、InitInput、AuraProbe
//! 和报文填充，以及 `app/Input/KeyboardListener.cs` 的输入过滤和重试参数。
//! 设备、描述符及打开结果均为外部观测值。

pub const ASUS_ID: u16 = 0x0b05;
pub const INPUT_ID: u8 = 0x5a;
pub const AURA_ID: u8 = 0x5d;
pub const MAIN_AURA_PIDS: &[u16] = &[
    0x1a30, 0x1854, 0x1869, 0x1866, 0x19b6, 0x1822, 0x1837, 0x1854, 0x184a, 0x183d, 0x8502, 0x1807,
    0x17e0, 0x1abe, 0x1b4c, 0x1b6e, 0x1b2c, 0x8854, 0x1ce7, 0x1ce6, 0x1bf2, 0x1bf3, 0x1cd7, 0x1cd8,
    0x4b42,
];
pub const REAR_LIGHT_PIDS: &[u16] = &[0x18c6];

pub const AURA_PRIMER: [u8; 15] = *b"\x5dASUS Tech.Inc.";
pub const AURA_QUERY: [u8; 6] = [0x5d, 0x05, 0x20, 0x31, 0x00, 0x20];
pub const LISTEN_OPEN_RETRIES: usize = 10;
pub const LISTEN_OPEN_DELAY_MS: u32 = 1000;
pub const LISTEN_ERROR_DELAY_MS: u32 = 300;
/// 找不到键盘时，第 `failed` 次（从 0 起）失败后等多久再找。源码十次后放弃，
/// 等下一次 `Init` 再开始；应用的监听线程一直在，所以改为每五秒找一次。
pub const fn listen_delay_ms(failed: usize) -> u32 {
    if failed < LISTEN_OPEN_RETRIES {
        LISTEN_OPEN_DELAY_MS
    } else {
        5000
    }
}

pub fn padded_feature(data: &[u8], length: usize) -> Option<Vec<u8>> {
    if data.len() > length {
        return None;
    }
    let mut result = vec![0; length];
    result[..data.len()].copy_from_slice(data);
    Some(result)
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AuraProbe {
    pub output: [&'static [u8]; 3],
    pub read_feature: Option<Vec<u8>>,
}

pub fn aura_probe(query: bool, feature_length: usize) -> AuraProbe {
    AuraProbe {
        output: [&[0x5d, 0xb9], &AURA_PRIMER, &AURA_QUERY],
        read_feature: query
            .then(|| padded_feature(&[AURA_ID], feature_length))
            .flatten(),
    }
}

pub fn probe_response(data: &[u8]) -> Option<&[u8]> {
    data.starts_with(&AURA_QUERY[..4]).then_some(data)
}

pub fn keyboard_event(data: &[u8], ally: bool) -> Option<u8> {
    match data {
        [INPUT_ID, 0, ..] if ally => Some(0),
        [INPUT_ID, event, ..] if *event != 0 && *event != 236 => Some(*event),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn listener_looks_every_second_ten_times_then_slows_down() {
        assert_eq!(listen_delay_ms(0), 1000);
        assert_eq!(listen_delay_ms(LISTEN_OPEN_RETRIES - 1), 1000);
        assert_eq!(listen_delay_ms(LISTEN_OPEN_RETRIES), 5000);
    }

    #[test]
    fn input_filters_header_release_and_reserved_event() {
        assert_eq!(keyboard_event(&[0x5a, 165, 9], false), Some(165));
        assert_eq!(keyboard_event(&[0x5a, 0], true), Some(0));
        assert_eq!(keyboard_event(&[0x5a, 0], false), None);
        assert_eq!(keyboard_event(&[0x5a, 236], true), None);
        assert_eq!(keyboard_event(&[0x5d, 8], true), None);
        assert_eq!(keyboard_event(&[0x5a], true), None);
    }

    #[test]
    fn probe_primes_before_optional_read_and_checks_four_bytes() {
        let probe = aura_probe(true, 6);
        assert_eq!(
            probe.output,
            [
                &[0x5d, 0xb9][..],
                b"]ASUS Tech.Inc.",
                &[0x5d, 5, 32, 49, 0, 32]
            ]
        );
        assert_eq!(probe.read_feature, Some(vec![0x5d, 0, 0, 0, 0, 0]));
        assert_eq!(aura_probe(false, 6).read_feature, None);
        assert_eq!(probe_response(&[0x5d, 5, 32]), None);
        assert_eq!(probe_response(&[0x5d, 5, 32, 48]), None);
        assert_eq!(
            probe_response(&[0x5d, 5, 32, 49, 99]),
            Some(&[0x5d, 5, 32, 49, 99][..])
        );
        assert_eq!(padded_feature(&[0x5a, 7], 1), None);
    }
}
