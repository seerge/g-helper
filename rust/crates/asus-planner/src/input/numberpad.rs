//! `app/Input/NumberPad.cs` 的 Ioctl、Init、Get、Set 请求与响应。
//! 请求仅包含控制码和缓冲区，不打开设备。

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Request {
    pub code: u32,
    pub buffer: [u8; 0x800],
}

fn request(code: u32, function: u32, value: u32) -> Request {
    let mut buffer = [0; 0x800];
    for (index, field) in [0x104_u32, 0x800, 0xff0000ff, function, 0xc, value]
        .into_iter()
        .enumerate()
    {
        buffer[index * 4..index * 4 + 4].copy_from_slice(&field.to_le_bytes());
    }
    Request { code, buffer }
}

pub fn get() -> Request {
    request(0x221444, 6, 0)
}

pub fn set(enabled: bool) -> Request {
    request(0x2215ec, 7, if enabled { 1 } else { 2 })
}

pub fn init(saved: Option<i32>) -> Option<Request> {
    (saved == Some(0)).then(|| set(false))
}

pub fn decode_get(success: bool, buffer: &[u8]) -> Option<bool> {
    match (success, buffer.get(20..24)) {
        (true, Some([1, 0, 0, 0])) => Some(true),
        (true, Some([2, 0, 0, 0])) => Some(false),
        _ => None,
    }
}

pub fn save_after_set(success: bool, enabled: bool) -> Option<i32> {
    success.then_some(i32::from(enabled))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ioctl_header_and_disabled_startup() {
        let get = get();
        assert_eq!(get.code, 0x221444);
        assert_eq!(
            get.buffer[..24],
            [
                4, 1, 0, 0, 0, 8, 0, 0, 255, 0, 0, 255, 6, 0, 0, 0, 12, 0, 0, 0, 0, 0, 0, 0
            ]
        );
        assert_eq!(get.buffer[24..], [0; 2024][..]);
        let set = init(Some(0)).unwrap();
        assert_eq!(set.code, 0x2215ec);
        assert_eq!(set.buffer[12..24], [7, 0, 0, 0, 12, 0, 0, 0, 2, 0, 0, 0]);
        assert_eq!(init(None), None);
        assert_eq!(init(Some(1)), None);
    }

    #[test]
    fn decode_requires_success_and_known_value() {
        let mut data = [0; 24];
        data[20] = 1;
        assert_eq!(decode_get(true, &data), Some(true));
        assert_eq!(decode_get(false, &data), None);
        data[20] = 2;
        assert_eq!(decode_get(true, &data), Some(false));
        data[21] = 1;
        assert_eq!(decode_get(true, &data), None);
        assert_eq!(decode_get(true, &data[..23]), None);
        assert_eq!(save_after_set(false, true), None);
        assert_eq!(save_after_set(true, false), Some(0));
    }
}
