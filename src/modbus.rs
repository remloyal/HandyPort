//! Modbus RTU：CRC16、组帧、请求/响应描述与增量帧解析。

/// 标准 Modbus RTU CRC16（多项式 0xA001，初值 0xFFFF），返回未交换字节序的值。
pub fn crc16(data: &[u8]) -> u16 {
    let mut crc: u16 = 0xFFFF;
    for &byte in data {
        crc ^= byte as u16;
        for _ in 0..8 {
            if crc & 1 != 0 {
                crc = (crc >> 1) ^ 0xA001;
            } else {
                crc >>= 1;
            }
        }
    }
    crc
}

/// 追加 CRC 低字节在前。
pub fn append_crc(frame: &mut Vec<u8>) {
    let crc = crc16(frame);
    frame.push((crc & 0xFF) as u8);
    frame.push((crc >> 8) as u8);
}

pub fn build_frame(addr: u8, fc: u8, payload: &[u8]) -> Vec<u8> {
    let mut frame = Vec::with_capacity(payload.len() + 4);
    frame.push(addr);
    frame.push(fc);
    frame.extend_from_slice(payload);
    append_crc(&mut frame);
    frame
}

pub fn crc_ok(frame: &[u8]) -> bool {
    if frame.len() < 4 {
        return false;
    }
    let len = frame.len();
    let expected = u16::from_le_bytes([frame[len - 2], frame[len - 1]]);
    crc16(&frame[..len - 2]) == expected
}

#[derive(Clone, Debug)]
pub struct ModbusFrame {
    #[allow(dead_code)]
    pub raw: Vec<u8>,
    pub summary: String,
    pub values: Vec<f32>,
}

/// 增量解析器：按方向（请求/响应）与功能码推算帧长，CRC 失败时丢首字节重新同步。
pub struct ModbusParser {
    buf: Vec<u8>,
    request: bool,
}

enum Step {
    NeedMore,
    Bad,
    Frame(ModbusFrame),
}

impl ModbusParser {
    pub fn new(request: bool) -> Self {
        Self { buf: Vec::new(), request }
    }

    pub fn reset(&mut self) {
        self.buf.clear();
    }

    pub fn push(&mut self, bytes: &[u8]) -> Vec<ModbusFrame> {
        self.buf.extend_from_slice(bytes);
        let mut frames = Vec::new();
        loop {
            match self.step() {
                Step::NeedMore => break,
                Step::Bad => {
                    if self.buf.is_empty() {
                        break;
                    }
                    self.buf.remove(0);
                    if self.buf.is_empty() {
                        break;
                    }
                }
                Step::Frame(frame) => frames.push(frame),
            }
        }
        if self.buf.len() > 1024 {
            let drop = self.buf.len() - 512;
            self.buf.drain(..drop);
        }
        frames
    }

    fn step(&mut self) -> Step {
        if self.buf.len() < 2 {
            return Step::NeedMore;
        }
        let fc = self.buf[1];

        let expected = match self.expected_len(fc) {
            Expected::Known(len) => len,
            Expected::NeedMore => return Step::NeedMore,
            Expected::Unknown => return self.step_unknown(),
        };

        if expected == 0 {
            return Step::Bad;
        }
        if self.buf.len() < expected {
            return Step::NeedMore;
        }
        let frame = &self.buf[..expected];
        if crc_ok(frame) {
            let raw = frame.to_vec();
            self.buf.drain(..expected);
            let (summary, values) = if self.request {
                describe_request(&raw)
            } else {
                describe_response(&raw)
            };
            Step::Frame(ModbusFrame { raw, summary, values })
        } else {
            Step::Bad
        }
    }

    fn expected_len(&self, fc: u8) -> Expected {
        if fc & 0x80 != 0 {
            return Expected::Known(5);
        }
        if self.request {
            match fc {
                1 | 2 | 3 | 4 | 5 | 6 => Expected::Known(8),
                0x0F | 0x10 => {
                    if self.buf.len() < 7 {
                        Expected::NeedMore
                    } else {
                        let byte_count = self.buf[6] as usize;
                        if byte_count == 0 || byte_count > 250 {
                            Expected::Known(0)
                        } else {
                            Expected::Known(9 + byte_count)
                        }
                    }
                }
                _ => Expected::Unknown,
            }
        } else {
            match fc {
                1 | 2 | 3 | 4 => {
                    if self.buf.len() < 3 {
                        Expected::NeedMore
                    } else {
                        let byte_count = self.buf[2] as usize;
                        if byte_count == 0 || byte_count > 250 {
                            Expected::Known(0)
                        } else {
                            Expected::Known(5 + byte_count)
                        }
                    }
                }
                5 | 6 | 0x0F | 0x10 => Expected::Known(8),
                _ => Expected::Unknown,
            }
        }
    }

    /// 未知功能码：在缓冲区内寻找 CRC 校验通过的前缀，找不到就丢弃首字节重新同步。
    fn step_unknown(&mut self) -> Step {
        if self.buf.len() < 6 {
            return Step::NeedMore;
        }
        let max = self.buf.len().min(260);
        for len in 4..=max {
            if crc_ok(&self.buf[..len]) {
                let raw = self.buf[..len].to_vec();
                self.buf.drain(..len);
                let (summary, values) = if self.request {
                    describe_request(&raw)
                } else {
                    describe_response(&raw)
                };
                return Step::Frame(ModbusFrame { raw, summary, values });
            }
        }
        Step::Bad
    }
}

enum Expected {
    Known(usize),
    NeedMore,
    Unknown,
}

fn be16(bytes: &[u8], at: usize) -> u16 {
    if at + 2 <= bytes.len() {
        u16::from_be_bytes([bytes[at], bytes[at + 1]])
    } else {
        0
    }
}

fn coil_bits(data: &[u8]) -> String {
    let mut out = String::new();
    'outer: for (byte_index, byte) in data.iter().enumerate() {
        for bit in 0..8 {
            if byte_index * 8 + bit >= 64 {
                out.push('…');
                break 'outer;
            }
            out.push(if byte & (1 << bit) != 0 { '1' } else { '0' });
        }
    }
    out
}

fn describe_request(raw: &[u8]) -> (String, Vec<f32>) {
    let addr = raw[0];
    let fc = raw[1];
    let payload = &raw[2..raw.len().saturating_sub(2)];
    let body = match fc & 0x7F {
        1 => format!(
            "读线圈 起始 0x{:04X} 数量 {}",
            be16(payload, 0),
            be16(payload, 2)
        ),
        2 => format!(
            "读离散输入 起始 0x{:04X} 数量 {}",
            be16(payload, 0),
            be16(payload, 2)
        ),
        3 => format!(
            "读保持寄存器 起始 0x{:04X} 数量 {}",
            be16(payload, 0),
            be16(payload, 2)
        ),
        4 => format!(
            "读输入寄存器 起始 0x{:04X} 数量 {}",
            be16(payload, 0),
            be16(payload, 2)
        ),
        5 => {
            let value = be16(payload, 2);
            let state = match value {
                0xFF00 => "ON",
                0x0000 => "OFF",
                _ => "无效值",
            };
            format!("写单个线圈 地址 0x{:04X} = {state}", be16(payload, 0))
        }
        6 => {
            let value = be16(payload, 2);
            format!(
                "写单个寄存器 地址 0x{:04X} = 0x{:04X} ({value})",
                be16(payload, 0),
                value
            )
        }
        0x0F => {
            let data = payload.get(5..).unwrap_or(&[]);
            format!(
                "写多个线圈 起始 0x{:04X} 数量 {} 数据 [{}]",
                be16(payload, 0),
                be16(payload, 2),
                coil_bits(data)
            )
        }
        0x10 => {
            let data = payload.get(5..).unwrap_or(&[]);
            let count = be16(payload, 2) as usize;
            let values: Vec<String> = (0..count.min(data.len() / 2))
                .map(|i| format!("0x{:04X}", be16(data, i * 2)))
                .collect();
            format!(
                "写多个寄存器 起始 0x{:04X} 数量 {} 数据 [{}]",
                be16(payload, 0),
                count,
                values.join(", ")
            )
        }
        _ => format!("功能码 0x{fc:02X}（未支持的请求）"),
    };
    (format!("从机 {addr} {body}"), Vec::new())
}

fn describe_response(raw: &[u8]) -> (String, Vec<f32>) {
    let addr = raw[0];
    let fc = raw[1];
    if fc & 0x80 != 0 {
        let code = raw.get(2).copied().unwrap_or(0);
        let meaning = match code {
            1 => "非法功能",
            2 => "非法数据地址",
            3 => "非法数据值",
            4 => "从机设备故障",
            5 => "确认",
            6 => "从机设备忙",
            8 => "存储奇偶校验错误",
            10 => "网关路径不可用",
            11 => "网关目标设备无响应",
            _ => "未知异常",
        };
        return (
            format!(
                "从机 {addr} 异常响应: 功能码 {:02X} 异常码 {code}（{meaning}）",
                fc & 0x7F
            ),
            Vec::new(),
        );
    }
    let payload = &raw[2..raw.len().saturating_sub(2)];
    match fc {
        1 | 2 => {
            let count = raw.get(2).copied().unwrap_or(0) as usize;
            let data = payload.get(1..).unwrap_or(&[]);
            let name = if fc == 1 { "读线圈" } else { "读离散输入" };
            (
                format!(
                    "从机 {addr} {name} 响应: {} 点 [{}]",
                    count * 8,
                    coil_bits(data)
                ),
                Vec::new(),
            )
        }
        3 | 4 => {
            let byte_count = raw.get(2).copied().unwrap_or(0) as usize;
            let data = payload.get(1..).unwrap_or(&[]);
            let count = byte_count / 2;
            let mut values = Vec::with_capacity(count);
            let mut parts = Vec::with_capacity(count);
            for i in 0..count {
                let value = be16(data, i * 2);
                values.push(value as f32);
                parts.push(format!("0x{value:04X}"));
            }
            let name = if fc == 3 { "读保持寄存器" } else { "读输入寄存器" };
            (
                format!(
                    "从机 {addr} {name} 响应: {count} 个寄存器 [{}]",
                    parts.join(", ")
                ),
                values,
            )
        }
        5 => {
            let value = be16(payload, 2);
            let state = if value == 0xFF00 { "ON" } else { "OFF" };
            (
                format!(
                    "从机 {addr} 写单个线圈确认 地址 0x{:04X} = {state}",
                    be16(payload, 0)
                ),
                Vec::new(),
            )
        }
        6 => {
            let value = be16(payload, 2);
            (
                format!(
                    "从机 {addr} 写单个寄存器确认 地址 0x{:04X} = 0x{value:04X} ({value})",
                    be16(payload, 0)
                ),
                Vec::new(),
            )
        }
        0x0F | 0x10 => {
            let name = if fc == 0x0F {
                "写多个线圈"
            } else {
                "写多个寄存器"
            };
            (
                format!(
                    "从机 {addr} {name} 确认 起始 0x{:04X} 数量 {}",
                    be16(payload, 0),
                    be16(payload, 2)
                ),
                Vec::new(),
            )
        }
        _ => (format!("从机 {addr} 功能码 0x{fc:02X} 响应"), Vec::new()),
    }
}

/// Modbus 组帧面板的输入状态。
#[derive(Clone)]
pub struct ModbusBuilder {
    pub addr: u8,
    pub fc: u8,
    pub start: u16,
    /// 03/04 为数量，06 为写入值。
    pub quantity: u16,
    /// 0x10 的写入寄存器值，逗号/空格分隔，支持 0x 前缀。
    pub values_text: String,
    pub error: Option<String>,
}

impl Default for ModbusBuilder {
    fn default() -> Self {
        Self {
            addr: 1,
            fc: 3,
            start: 0,
            quantity: 10,
            values_text: String::new(),
            error: None,
        }
    }
}

impl ModbusBuilder {
    pub fn build(&self) -> Result<Vec<u8>, String> {
        if self.addr == 0 || self.addr > 247 {
            return Err("从机地址需在 1..=247".to_string());
        }
        let start = [self.start.to_be_bytes()[0], self.start.to_be_bytes()[1]];
        match self.fc {
            1 | 2 => {
                if self.quantity == 0 || self.quantity > 2000 {
                    return Err("线圈/离散输入数量需在 1..=2000".to_string());
                }
                let qty = self.quantity.to_be_bytes();
                Ok(build_frame(self.addr, self.fc, &[start[0], start[1], qty[0], qty[1]]))
            }
            3 | 4 => {
                if self.quantity == 0 || self.quantity > 125 {
                    return Err("寄存器数量需在 1..=125".to_string());
                }
                let qty = self.quantity.to_be_bytes();
                Ok(build_frame(self.addr, self.fc, &[start[0], start[1], qty[0], qty[1]]))
            }
            5 => {
                let value = match self.quantity {
                    0 => 0x0000u16,
                    1 => 0xFF00u16,
                    _ => return Err("线圈值只能是 0(OFF) 或 1(ON)".to_string()),
                };
                let value = value.to_be_bytes();
                Ok(build_frame(self.addr, 5, &[start[0], start[1], value[0], value[1]]))
            }
            6 => {
                let value = self.quantity.to_be_bytes();
                Ok(build_frame(self.addr, 6, &[start[0], start[1], value[0], value[1]]))
            }
            0x0F => {
                let bits = parse_bit_list(&self.values_text)?;
                if bits.is_empty() || bits.len() > 1968 {
                    return Err("线圈数量需在 1..=1968".to_string());
                }
                let qty = (bits.len() as u16).to_be_bytes();
                let byte_count = bits.len().div_ceil(8);
                let mut payload = vec![start[0], start[1], qty[0], qty[1], byte_count as u8];
                payload.resize(payload.len() + byte_count, 0);
                for (index, bit) in bits.iter().enumerate() {
                    if *bit {
                        payload[5 + index / 8] |= 1 << (index % 8);
                    }
                }
                Ok(build_frame(self.addr, 0x0F, &payload))
            }
            0x10 => {
                let values = parse_u16_list(&self.values_text)?;
                if values.is_empty() || values.len() > 123 {
                    return Err("写入寄存器数量需在 1..=123".to_string());
                }
                let qty = (values.len() as u16).to_be_bytes();
                let mut payload = vec![start[0], start[1], qty[0], qty[1], (values.len() * 2) as u8];
                for value in values {
                    payload.extend_from_slice(&value.to_be_bytes());
                }
                Ok(build_frame(self.addr, 0x10, &payload))
            }
            other => Err(format!("不支持的功能码 0x{other:02X}")),
        }
    }
}

/// 解析线圈值列表（1/0 或 on/off，逗号/空白分隔）。
pub fn parse_bit_list(text: &str) -> Result<Vec<bool>, String> {
    let mut bits = Vec::new();
    for token in text.split(|c: char| {
        c.is_whitespace() || c == ',' || c == ';' || c == '，'
    }) {
        if token.is_empty() {
            continue;
        }
        match token {
            "1" | "on" | "ON" | "true" | "True" => bits.push(true),
            "0" | "off" | "OFF" | "false" | "False" => bits.push(false),
            _ => return Err(format!("无效的线圈值: {token}")),
        }
    }
    Ok(bits)
}

pub fn parse_u16_list(text: &str) -> Result<Vec<u16>, String> {
    let mut values = Vec::new();
    for token in text.split(|c: char| c.is_whitespace() || c == ',' || c == ';') {
        if token.is_empty() {
            continue;
        }
        let parsed = match token.strip_prefix("0x").or_else(|| token.strip_prefix("0X")) {
            Some(hex) => u16::from_str_radix(hex, 16),
            None => token.parse::<u16>(),
        };
        match parsed {
            Ok(value) => values.push(value),
            Err(_) => return Err(format!("无效的寄存器值: {token}")),
        }
    }
    Ok(values)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crc_matches_known_frame() {
        // 01 03 00 00 00 0A C5 CD
        let frame = build_frame(1, 3, &[0, 0, 0, 10]);
        assert_eq!(frame, vec![0x01, 0x03, 0x00, 0x00, 0x00, 0x0A, 0xC5, 0xCD]);
        assert!(crc_ok(&frame));
    }

    #[test]
    fn parses_request_and_multi_frame() {
        let req = build_frame(1, 0x10, &[0, 1, 0, 2, 4, 0, 10, 0, 20]);
        let mut parser = ModbusParser::new(true);
        let frames = parser.push(&req);
        assert_eq!(frames.len(), 1);
        assert!(frames[0].summary.contains("写多个寄存器"));
        assert!(frames[0].summary.contains("0x000A"));
    }

    #[test]
    fn parses_response_registers_and_exception() {
        let mut resp = Vec::new();
        resp.extend_from_slice(&[1, 3, 4, 0, 1, 0, 2]);
        append_crc(&mut resp);
        let mut parser = ModbusParser::new(false);
        let frames = parser.push(&resp);
        assert_eq!(frames.len(), 1);
        assert_eq!(frames[0].values, vec![1.0, 2.0]);
        assert!(frames[0].summary.contains("0x0001"));

        let exception = vec![0x01, 0x83, 0x02, 0xC0, 0xF1];
        let frames = parser.push(&exception);
        assert_eq!(frames.len(), 1);
        assert!(frames[0].summary.contains("非法数据地址"));
    }

    #[test]
    fn resyncs_after_garbage() {
        let mut resp = Vec::new();
        resp.extend_from_slice(&[1, 3, 2, 0, 0x2A]);
        append_crc(&mut resp);
        let mut parser = ModbusParser::new(false);
        let mut data = vec![0xFF, 0x00, 0x55];
        data.extend_from_slice(&resp);
        let frames = parser.push(&data);
        assert_eq!(frames.len(), 1);
        assert_eq!(frames[0].values, vec![42.0]);
    }

    #[test]
    fn builder_validates_and_builds() {
        let mut b = ModbusBuilder::default();
        let frame = b.build().unwrap();
        assert_eq!(frame.len(), 8);
        b.fc = 0x10;
        b.values_text = "0x1234, 5".to_string();
        let frame = b.build().unwrap();
        assert_eq!(frame[6], 4); // byte count
        assert!(crc_ok(&frame));
        b.values_text = "abc".to_string();
        assert!(b.build().is_err());

        // 01 读线圈 / 05 写单线圈 / 0F 写多线圈
        let mut b = ModbusBuilder::default();
        b.fc = 1;
        b.quantity = 10;
        let frame = b.build().unwrap();
        assert_eq!(frame[1], 1);
        b.fc = 5;
        b.quantity = 1;
        let frame = b.build().unwrap();
        assert!(frame[4..6] == [0xFF, 0x00]);
        b.fc = 0x0F;
        b.values_text = "1,0,1,1".to_string();
        let frame = b.build().unwrap();
        assert_eq!(frame[6], 1); // byte count
        assert_eq!(frame[7], 0b0000_1101);
        assert!(crc_ok(&frame));
        b.fc = 5;
        b.quantity = 2;
        assert!(b.build().is_err());
    }
}
