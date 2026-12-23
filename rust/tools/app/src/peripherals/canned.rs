//! 没有实物时查看窗口用的假设备，相当于源码的 `TestMode`。
//!
//! 在 `devices.json` 里写 `keyboard_test` 或 `mouse_test`（USB 产品编号，例如 `"0x1A83"`），
//! 或把 `headset_test` 设为 1。写入只记进日志。

use super::{Gone, Kind, Port, hex};

pub struct Canned {
    kind: Kind,
    name: &'static str,
    answer: Option<Vec<u8>>,
}

impl Canned {
    pub fn new(kind: Kind, name: &'static str) -> Self {
        Self {
            kind,
            name,
            answer: None,
        }
    }

    /// `FakeResponse`：重复报头，并填上几个像样的数值。
    fn reply(&self, packet: &[u8]) -> Vec<u8> {
        let mut answer = vec![0; packet.len()];
        let mut fill = |head: usize, values: &[(usize, u8)]| {
            answer[..head].copy_from_slice(&packet[..head]);
            for (index, value) in values {
                answer[*index] = *value;
            }
        };
        match (self.kind, packet[1], packet[2]) {
            (Kind::Keyboard, 0x12, 0x01) => fill(3, &[(6, 77), (9, 1)]),
            (Kind::Keyboard, ..) => fill(3, &[]),
            (Kind::Headset, 0x12, 0x07) => fill(5, &[(5, 5), (6, 77), (7, 20), (8, 1)]),
            (Kind::Headset, 0x12, 0x08 | 0x13 | 0x24) => fill(5, &[(5, 1)]),
            (Kind::Headset, 0x12, 0x03) => fill(5, &[(5, 1), (6, 100), (7, 255)]),
            (Kind::Headset, 0x12, 0x21) => {
                fill(5, &[(5, 1)]);
                answer[6..16].fill(50);
            }
            (Kind::Headset, 0x12, 0x19) => fill(5, &[(5, 10)]),
            (Kind::Headset, 0x41, 0x20) => fill(5, &[(5, 1), (6, 1)]),
            (Kind::Headset, ..) => fill(5, &[]),
            (_, 0x12, 0x07) => fill(4, &[(5, 80), (6, 2), (7, 20)]),
            (_, 0x12, 0x00) => fill(4, &[(11, 1), (12, 2)]),
            (_, 0x12, 0x04) => fill(4, &[(5, 7), (7, 15), (13, 3)]),
            _ => fill(4, &[]),
        }
        answer
    }
}

impl Port for Canned {
    fn write(&mut self, packet: &[u8]) -> Result<(), Gone> {
        let shown = if self.kind == Kind::Headset { 16 } else { 21 };
        super::log(&format!("{} (Test): {}", self.name, hex(packet, shown)));
        self.answer = Some(self.reply(packet));
        Ok(())
    }

    fn read(&mut self, buffer: &mut [u8], _: u8) -> Result<usize, Gone> {
        let Some(answer) = self.answer.take() else {
            return Ok(0);
        };
        let length = answer.len().min(buffer.len());
        buffer[..length].copy_from_slice(&answer[..length]);
        Ok(length)
    }

    fn drain(&mut self, _: usize) {
        self.answer = None;
    }

    fn set_feature(&mut self, packet: &[u8]) -> Result<(), Gone> {
        self.write(packet)
    }

    fn get_feature(&mut self, seed: &[u8]) -> Result<Vec<u8>, Gone> {
        Ok(self.answer.take().unwrap_or_else(|| seed.to_vec()))
    }

    fn test(&self) -> bool {
        true
    }

    fn scsi(&mut self, _: &[Vec<u8>]) -> bool {
        true
    }
}
