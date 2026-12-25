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

/// 批量轮询表的一行：从机地址、功能码、起始地址、数量。
#[derive(Clone, Debug)]
pub struct ModbusTableEntry {
    pub addr: u8,
    pub fc: u8,
    pub start: u16,
    pub quantity: u16,
}

fn parse_table_number(token: &str) -> Option<u32> {
    match token.strip_prefix("0x").or_else(|| token.strip_prefix("0X")) {
        Some(hex) => u32::from_str_radix(hex, 16).ok(),
        None => token.parse::<u32>().ok(),
    }
}

/// 解析批量轮询表文本：每行一条 `从机 功能码 起始 数量`，空白或逗号分隔。
pub fn parse_table_entries(text: &str) -> Result<Vec<ModbusTableEntry>, String> {
    let mut entries = Vec::new();
    for (index, line) in text.lines().enumerate() {
        let line_no = index + 1;
        let tokens: Vec<&str> = line
            .split(|c: char| c.is_whitespace() || c == ',' || c == '，')
            .filter(|token| !token.is_empty())
            .collect();
        if tokens.is_empty() {
            continue;
        }
        if tokens.len() != 4 {
            return Err(format!(
                "第 {line_no} 行：需要 4 项（从机 功能码 起始 数量）"
            ));
        }
        let mut nums = [0u32; 4];
        for (slot, token) in nums.iter_mut().zip(tokens) {
            *slot =
                parse_table_number(token).ok_or_else(|| format!("第 {line_no} 行：无效数值 {token}"))?;
        }
        let [addr, fc, start, quantity] = nums;
        if !(1..=247).contains(&addr) {
            return Err(format!("第 {line_no} 行：从机地址需在 1..=247"));
        }
        let max_qty = match fc {
            1 | 2 => 2000,
            3 | 4 => 125,
            _ => return Err(format!("第 {line_no} 行：功能码仅支持 1/2/3/4")),
        };
        if start > 65535 {
            return Err(format!("第 {line_no} 行：起始地址需在 0..=65535"));
        }
        if !(1..=max_qty).contains(&quantity) {
            return Err(format!("第 {line_no} 行：数量需在 1..={max_qty}"));
        }
        entries.push(ModbusTableEntry {
            addr: addr as u8,
            fc: fc as u8,
            start: start as u16,
            quantity: quantity as u16,
        });
    }
    Ok(entries)
}

/// 由表项构造读请求帧（01/02/03/04）。
pub fn build_read_request(entry: &ModbusTableEntry) -> Result<Vec<u8>, String> {
    if !(1..=247).contains(&entry.addr) {
        return Err("从机地址需在 1..=247".to_string());
    }
    let max_qty = match entry.fc {
        1 | 2 => 2000,
        3 | 4 => 125,
        other => return Err(format!("不支持的功能码 0x{other:02X}")),
    };
    if entry.quantity == 0 || entry.quantity > max_qty {
        return Err(format!("数量需在 1..={max_qty}"));
    }
    let start = entry.start.to_be_bytes();
    let qty = entry.quantity.to_be_bytes();
    Ok(build_frame(
        entry.addr,
        entry.fc,
        &[start[0], start[1], qty[0], qty[1]],
    ))
}

/// 解码批量轮询请求对应的响应帧；返回位值（"1"/"0"）或寄存器值（"0xXXXX"）。
pub fn decode_table_response(
    entry: &ModbusTableEntry,
    frame: &[u8],
) -> Result<Vec<String>, String> {
    if !crc_ok(frame) {
        return Err("CRC 校验失败".to_string());
    }
    if frame.len() < 5 {
        return Err("响应帧过短".to_string());
    }
    if frame[0] != entry.addr {
        return Err(format!(
            "从机地址不匹配: 期望 {} 实际 {}",
            entry.addr, frame[0]
        ));
    }
    let fc = frame[1];
    if fc & 0x80 != 0 {
        let code = frame[2];
        return Err(format!("异常码 {code}（{}）", exception_meaning(code)));
    }
    if fc != entry.fc {
        return Err(format!("功能码不匹配: 期望 {} 实际 {fc}", entry.fc));
    }
    let byte_count = frame[2] as usize;
    let data = &frame[3..frame.len() - 2];
    if data.len() != byte_count {
        return Err(format!(
            "字节数不匹配: 声明 {byte_count} 实际 {}",
            data.len()
        ));
    }
    let qty = entry.quantity as usize;
    match fc {
        1 | 2 => {
            if byte_count != qty.div_ceil(8) {
                return Err(format!(
                    "字节数不匹配: 数量 {qty} 需要 {} 字节",
                    qty.div_ceil(8)
                ));
            }
            let mut values = Vec::with_capacity(qty);
            for i in 0..qty {
                let bit = (data[i / 8] >> (i % 8)) & 1;
                values.push(if bit != 0 { "1" } else { "0" }.to_string());
            }
            Ok(values)
        }
        3 | 4 => {
            if byte_count != qty * 2 {
                return Err(format!(
                    "字节数不匹配: 数量 {qty} 需要 {} 字节",
                    qty * 2
                ));
            }
            Ok((0..qty)
                .map(|i| format!("0x{:04X}", be16(data, i * 2)))
                .collect())
        }
        other => Err(format!("不支持的功能码 0x{other:02X}")),
    }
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
                1 | 2 | 3 | 4 | 5 | 6 | 0x08 => Expected::Known(8),
                0x11 => Expected::Known(4),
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
                5 | 6 | 0x08 | 0x0F | 0x10 => Expected::Known(8),
                0x11 => {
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
        0x08 => {
            let sub = be16(payload, 0);
            let data = be16(payload, 2);
            let name = if sub == 0 { "（返回查询数据）" } else { "" };
            format!("诊断 子功能 0x{sub:04X} 数据 0x{data:04X}{name}")
        }
        0x11 => "报告从站 ID".to_string(),
        _ => format!("功能码 0x{fc:02X}（未支持的请求）"),
    };
    (format!("从机 {addr} {body}"), Vec::new())
}

fn exception_meaning(code: u8) -> &'static str {
    match code {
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
    }
}

fn describe_response(raw: &[u8]) -> (String, Vec<f32>) {
    let addr = raw[0];
    let fc = raw[1];
    if fc & 0x80 != 0 {
        let code = raw.get(2).copied().unwrap_or(0);
        let meaning = exception_meaning(code);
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
        0x08 => {
            let sub = be16(payload, 0);
            let data = be16(payload, 2);
            (
                format!("从机 {addr} 诊断响应 子功能 0x{sub:04X} 数据 0x{data:04X}"),
                Vec::new(),
            )
        }
        0x11 => {
            let byte_count = raw.get(2).copied().unwrap_or(0) as usize;
            let data = payload.get(1..).unwrap_or(&[]);
            let server_id = data.first().copied().unwrap_or(0);
            let state = match data.get(1).copied().unwrap_or(0) {
                0xFF => "ON",
                0x00 => "OFF",
                _ => "未知",
            };
            let extra: Vec<String> = data
                .iter()
                .skip(2)
                .take(byte_count.saturating_sub(2))
                .map(|b| format!("{b:02X}"))
                .collect();
            (
                format!(
                    "从机 {addr} 报告从站 ID: 设备 ID 0x{server_id:02X} 运行状态 {state} 附加数据 [{}]",
                    extra.join(" ")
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
    /// 08 为子功能，其余为起始地址。
    pub start: u16,
    /// 03/04 为数量，06 为写入值，08 为数据值。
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
            0x08 => {
                let data = self.quantity.to_be_bytes();
                Ok(build_frame(self.addr, 0x08, &[start[0], start[1], data[0], data[1]]))
            }
            0x11 => Ok(build_frame(self.addr, 0x11, &[])),
            other => Err(format!("不支持的功能码 0x{other:02X}")),
        }
    }
}

/// Modbus 从站模拟的数据存储：线圈与寄存器各至少 256 个。
#[derive(Clone, Debug)]
pub struct SlaveStore {
    pub coils: Vec<bool>,
    pub registers: Vec<u16>,
}

impl Default for SlaveStore {
    fn default() -> Self {
        Self {
            coils: vec![false; 256],
            registers: vec![0; 256],
        }
    }
}

impl SlaveStore {
    /// 从文本加载数据：空文本重置为 256 个默认值；非空则替换并补足到至少 256 个。
    /// 线圈或寄存器任一解析失败时不修改现有数据。
    pub fn apply_text(&mut self, coils_text: &str, regs_text: &str) -> Result<(), String> {
        let mut coils = if coils_text.trim().is_empty() {
            vec![false; 256]
        } else {
            let mut parsed = parse_bit_list(coils_text)?;
            parsed.resize(parsed.len().max(256), false);
            parsed
        };
        let mut registers = if regs_text.trim().is_empty() {
            vec![0u16; 256]
        } else {
            let mut parsed = parse_u16_list(regs_text)?;
            parsed.resize(parsed.len().max(256), 0);
            parsed
        };
        std::mem::swap(&mut self.coils, &mut coils);
        std::mem::swap(&mut self.registers, &mut registers);
        Ok(())
    }

    /// 处理一帧请求，返回响应帧；CRC 错误、过短或广播地址不响应。
    pub fn handle_request(&mut self, request: &[u8]) -> Option<Vec<u8>> {
        if request.len() < 4 || !crc_ok(request) {
            return None;
        }
        let addr = request[0];
        let broadcast = addr == 0;
        let fc = request[1];
        let payload = &request[2..request.len() - 2];
        let exception = |code: u8| {
            if broadcast {
                None
            } else {
                Some(build_frame(addr, fc | 0x80, &[code]))
            }
        };
        let reply = |fc: u8, body: &[u8]| {
            if broadcast {
                None
            } else {
                Some(build_frame(addr, fc, body))
            }
        };

        match fc {
            1 | 2 => {
                if payload.len() != 4 {
                    return exception(3);
                }
                let start = be16(payload, 0) as usize;
                let qty = be16(payload, 2) as usize;
                if !(1..=2000).contains(&qty) {
                    return exception(3);
                }
                if start + qty > self.coils.len() {
                    return exception(2);
                }
                let byte_count = qty.div_ceil(8);
                let mut data = vec![0u8; byte_count];
                for i in 0..qty {
                    if self.coils[start + i] {
                        data[i / 8] |= 1 << (i % 8);
                    }
                }
                let mut body = vec![byte_count as u8];
                body.extend_from_slice(&data);
                reply(fc, &body)
            }
            3 | 4 => {
                if payload.len() != 4 {
                    return exception(3);
                }
                let start = be16(payload, 0) as usize;
                let qty = be16(payload, 2) as usize;
                if !(1..=125).contains(&qty) {
                    return exception(3);
                }
                if start + qty > self.registers.len() {
                    return exception(2);
                }
                let mut body = Vec::with_capacity(1 + qty * 2);
                body.push((qty * 2) as u8);
                for i in 0..qty {
                    body.extend_from_slice(&self.registers[start + i].to_be_bytes());
                }
                reply(fc, &body)
            }
            5 => {
                if payload.len() != 4 {
                    return exception(3);
                }
                let index = be16(payload, 0) as usize;
                if index >= self.coils.len() {
                    return exception(2);
                }
                let on = match be16(payload, 2) {
                    0xFF00 => true,
                    0x0000 => false,
                    _ => return exception(3),
                };
                self.coils[index] = on;
                if broadcast {
                    None
                } else {
                    Some(request.to_vec())
                }
            }
            6 => {
                if payload.len() != 4 {
                    return exception(3);
                }
                let index = be16(payload, 0) as usize;
                if index >= self.registers.len() {
                    return exception(2);
                }
                self.registers[index] = be16(payload, 2);
                if broadcast {
                    None
                } else {
                    Some(request.to_vec())
                }
            }
            0x0F => {
                if payload.len() < 5 {
                    return exception(3);
                }
                let start_u16 = be16(payload, 0);
                let start = start_u16 as usize;
                let qty_u16 = be16(payload, 2);
                let qty = qty_u16 as usize;
                let byte_count = payload[4] as usize;
                if qty == 0
                    || qty > 1968
                    || byte_count != qty.div_ceil(8)
                    || payload.len() != 5 + byte_count
                {
                    return exception(3);
                }
                if start + qty > self.coils.len() {
                    return exception(2);
                }
                for i in 0..qty {
                    self.coils[start + i] = payload[5 + i / 8] & (1 << (i % 8)) != 0;
                }
                let mut body = Vec::with_capacity(4);
                body.extend_from_slice(&start_u16.to_be_bytes());
                body.extend_from_slice(&qty_u16.to_be_bytes());
                reply(0x0F, &body)
            }
            0x10 => {
                if payload.len() < 5 {
                    return exception(3);
                }
                let start_u16 = be16(payload, 0);
                let start = start_u16 as usize;
                let qty_u16 = be16(payload, 2);
                let qty = qty_u16 as usize;
                let byte_count = payload[4] as usize;
                if qty == 0
                    || qty > 123
                    || byte_count != qty * 2
                    || payload.len() != 5 + byte_count
                {
                    return exception(3);
                }
                if start + qty > self.registers.len() {
                    return exception(2);
                }
                for i in 0..qty {
                    self.registers[start + i] = be16(payload, 5 + i * 2);
                }
                let mut body = Vec::with_capacity(4);
                body.extend_from_slice(&start_u16.to_be_bytes());
                body.extend_from_slice(&qty_u16.to_be_bytes());
                reply(0x10, &body)
            }
            0x08 => {
                if payload.len() != 4 {
                    return exception(3);
                }
                // 仅支持子功能 0：返回查询数据（回显请求）
                if be16(payload, 0) != 0 {
                    return exception(1);
                }
                if broadcast {
                    None
                } else {
                    Some(request.to_vec())
                }
            }
            0x11 => reply(0x11, &[0x02, 0x01, 0xFF]),
            _ => exception(1),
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
    fn parses_diagnostics_and_report_server_id() {
        // 08 请求与响应同形
        let frame = build_frame(1, 0x08, &[0, 0, 0x12, 0x34]);
        let mut req_parser = ModbusParser::new(true);
        let frames = req_parser.push(&frame);
        assert_eq!(frames.len(), 1);
        assert!(frames[0].summary.contains("诊断 子功能 0x0000 数据 0x1234"));
        assert!(frames[0].summary.contains("返回查询数据"));

        let mut resp_parser = ModbusParser::new(false);
        let frames = resp_parser.push(&frame);
        assert_eq!(frames.len(), 1);
        assert!(frames[0].summary.contains("诊断响应 子功能 0x0000 数据 0x1234"));

        // 11 请求固定 4 字节
        let req = build_frame(2, 0x11, &[]);
        let mut parser = ModbusParser::new(true);
        let frames = parser.push(&req);
        assert_eq!(frames.len(), 1);
        assert!(frames[0].summary.contains("从机 2 报告从站 ID"));

        // 11 响应按 byte_count 等待完整帧
        let resp = build_frame(1, 0x11, &[0x02, 0x01, 0xFF]);
        let mut parser = ModbusParser::new(false);
        let mut frames = Vec::new();
        for byte in &resp[..resp.len() - 1] {
            frames.extend(parser.push(&[*byte]));
            assert!(frames.is_empty());
        }
        frames.extend(parser.push(&resp[resp.len() - 1..]));
        assert_eq!(frames.len(), 1);
        assert!(frames[0].summary.contains("设备 ID 0x01"));
        assert!(frames[0].summary.contains("运行状态 ON"));
        assert!(frames[0].summary.contains("附加数据 []"));

        // 带附加数据
        let resp = build_frame(1, 0x11, &[0x04, 0x02, 0x00, 0xAA, 0xBB]);
        let frames = parser.push(&resp);
        assert_eq!(frames.len(), 1);
        assert!(frames[0].summary.contains("设备 ID 0x02"));
        assert!(frames[0].summary.contains("运行状态 OFF"));
        assert!(frames[0].summary.contains("附加数据 [AA BB]"));

        // byte_count = 0 视为非法并重同步
        let mut parser = ModbusParser::new(false);
        let frames = parser.push(&[0x01, 0x11, 0x00, 0x00, 0x00]);
        assert!(frames.is_empty());
    }

    #[test]
    fn builder_builds_diagnostics_and_report_server_id() {
        let mut b = ModbusBuilder::default();
        b.fc = 0x08;
        b.start = 0;
        b.quantity = 0x1234;
        let frame = b.build().unwrap();
        assert_eq!(frame, vec![0x01, 0x08, 0x00, 0x00, 0x12, 0x34, 0xED, 0x7C]);
        assert_eq!(frame.len(), 8);
        assert!(crc_ok(&frame));

        b.fc = 0x11;
        let frame = b.build().unwrap();
        assert_eq!(frame, vec![0x01, 0x11, 0xC0, 0x2C]);
        assert_eq!(frame.len(), 4);
        assert!(crc_ok(&frame));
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

    #[test]
    fn slave_store_apply_text_resets_and_validates() {
        let mut store = SlaveStore::default();
        assert_eq!(store.coils.len(), 256);
        assert_eq!(store.registers.len(), 256);
        assert!(store.coils.iter().all(|bit| !*bit));
        assert!(store.registers.iter().all(|value| *value == 0));

        store.apply_text("1,0,1", "0x1234 5").unwrap();
        assert_eq!(store.coils.len(), 256);
        assert_eq!(&store.coils[..4], &[true, false, true, false]);
        assert!(store.coils[4..].iter().all(|bit| !*bit));
        assert_eq!(&store.registers[..3], &[0x1234, 5, 0]);

        // 解析失败时不修改现有数据
        assert!(store.apply_text("1", "bad").is_err());
        assert_eq!(&store.registers[..2], &[0x1234, 5]);

        // 空文本重置为 256 个默认值
        store.apply_text("", "").unwrap();
        assert_eq!(store.coils.len(), 256);
        assert!(store.coils.iter().all(|bit| !*bit));
        assert!(store.registers.iter().all(|value| *value == 0));

        // 超过 256 个时保留实际长度
        let many = vec!["1"; 300].join(",");
        let regs = vec!["7"; 270].join(" ");
        store.apply_text(&many, &regs).unwrap();
        assert_eq!(store.coils.len(), 300);
        assert_eq!(store.registers.len(), 270);
    }

    #[test]
    fn slave_reads_registers_and_writes_single_register() {
        let mut store = SlaveStore::default();
        store.apply_text("", "0x1234, 0xABCD, 7").unwrap();

        // 03 读保持寄存器
        let req = build_frame(1, 3, &[0, 0, 0, 3]);
        let resp = store.handle_request(&req).unwrap();
        assert_eq!(resp, build_frame(1, 3, &[6, 0x12, 0x34, 0xAB, 0xCD, 0, 7]));
        assert!(crc_ok(&resp));

        // 04 读输入寄存器共用寄存器存储
        let req = build_frame(1, 4, &[0, 1, 0, 2]);
        assert_eq!(
            store.handle_request(&req).unwrap(),
            build_frame(1, 4, &[4, 0xAB, 0xCD, 0, 7])
        );

        // 06 写单个寄存器后 03 读回
        let req = build_frame(1, 6, &[0, 2, 0x56, 0x78]);
        assert_eq!(store.handle_request(&req).unwrap(), req);
        let req = build_frame(1, 3, &[0, 2, 0, 1]);
        assert_eq!(
            store.handle_request(&req).unwrap(),
            build_frame(1, 3, &[2, 0x56, 0x78])
        );
    }

    #[test]
    fn slave_reads_and_writes_coils() {
        let mut store = SlaveStore::default();
        store.apply_text("1,0,0,1", "").unwrap();

        // 01 读线圈：LSB 在前，bit0 与 bit3 为 1
        let req = build_frame(1, 1, &[0, 0, 0, 4]);
        assert_eq!(
            store.handle_request(&req).unwrap(),
            build_frame(1, 1, &[1, 0b0000_1001])
        );
        // 02 读离散输入共用线圈存储
        let req = build_frame(1, 2, &[0, 1, 0, 2]);
        assert_eq!(
            store.handle_request(&req).unwrap(),
            build_frame(1, 2, &[1, 0])
        );

        // 05 写单个线圈 ON，回显请求
        let req = build_frame(1, 5, &[0, 1, 0xFF, 0x00]);
        assert_eq!(store.handle_request(&req).unwrap(), req);
        assert!(store.coils[1]);

        // 0F 写多个线圈：起始 2，数量 4，数据 1,0,1,0
        let req = build_frame(1, 0x0F, &[0, 2, 0, 4, 1, 0b0000_0101]);
        assert_eq!(
            store.handle_request(&req).unwrap(),
            build_frame(1, 0x0F, &[0, 2, 0, 4])
        );
        // 读回起始 1 数量 4：1,1,0,1 => LSB 在前 0b0000_1011
        let req = build_frame(1, 1, &[0, 1, 0, 4]);
        assert_eq!(
            store.handle_request(&req).unwrap(),
            build_frame(1, 1, &[1, 0b0000_1011])
        );
    }

    #[test]
    fn slave_diagnostics_and_report_server_id() {
        let mut store = SlaveStore::default();
        // 08 子功能 0 回显请求；广播不响应
        let req = build_frame(1, 0x08, &[0, 0, 0x12, 0x34]);
        assert_eq!(store.handle_request(&req).unwrap(), req);
        let broadcast = build_frame(0, 0x08, &[0, 0, 0, 0]);
        assert!(store.handle_request(&broadcast).is_none());
        // 其他子功能 -> 非法功能；负载长度错误 -> 非法数据值
        let req = build_frame(1, 0x08, &[0, 1, 0, 0]);
        assert_eq!(
            store.handle_request(&req).unwrap(),
            build_frame(1, 0x88, &[1])
        );
        let req = build_frame(1, 0x08, &[0, 0, 0]);
        assert_eq!(
            store.handle_request(&req).unwrap(),
            build_frame(1, 0x88, &[3])
        );

        // 11 报告从站 ID；广播不响应
        let req = build_frame(1, 0x11, &[]);
        assert_eq!(
            store.handle_request(&req).unwrap(),
            build_frame(1, 0x11, &[0x02, 0x01, 0xFF])
        );
        let broadcast = build_frame(0, 0x11, &[]);
        assert!(store.handle_request(&broadcast).is_none());
    }

    #[test]
    fn slave_writes_multiple_registers() {
        let mut store = SlaveStore::default();
        let req = build_frame(1, 0x10, &[0, 1, 0, 2, 4, 0x11, 0x11, 0x22, 0x22]);
        assert_eq!(
            store.handle_request(&req).unwrap(),
            build_frame(1, 0x10, &[0, 1, 0, 2])
        );
        assert_eq!(store.registers[1], 0x1111);
        assert_eq!(store.registers[2], 0x2222);
        let req = build_frame(1, 3, &[0, 1, 0, 2]);
        assert_eq!(
            store.handle_request(&req).unwrap(),
            build_frame(1, 3, &[4, 0x11, 0x11, 0x22, 0x22])
        );
    }

    #[test]
    fn slave_exceptions_for_bad_requests() {
        let mut store = SlaveStore::default();

        // 未支持功能码 -> 非法功能 0x01
        let req = build_frame(1, 7, &[0, 0, 0, 1]);
        assert_eq!(
            store.handle_request(&req).unwrap(),
            build_frame(1, 0x87, &[1])
        );

        // 读寄存器数量非法 -> 0x03；地址越界 -> 0x02
        let req = build_frame(1, 3, &[0, 0, 0, 0]);
        assert_eq!(
            store.handle_request(&req).unwrap(),
            build_frame(1, 0x83, &[3])
        );
        let req = build_frame(1, 3, &[0, 0, 0, 126]);
        assert_eq!(
            store.handle_request(&req).unwrap(),
            build_frame(1, 0x83, &[3])
        );
        let req = build_frame(1, 3, &[0, 0xFF, 0, 2]);
        assert_eq!(
            store.handle_request(&req).unwrap(),
            build_frame(1, 0x83, &[2])
        );
        // 读取长度不足
        let req = build_frame(1, 3, &[0, 0]);
        assert_eq!(
            store.handle_request(&req).unwrap(),
            build_frame(1, 0x83, &[3])
        );

        // 线圈读取数量越界 -> 0x03；地址越界 -> 0x02
        let req = build_frame(1, 1, &[0, 0, 0x07, 0xD1]);
        assert_eq!(
            store.handle_request(&req).unwrap(),
            build_frame(1, 0x81, &[3])
        );
        let req = build_frame(1, 1, &[0x01, 0x00, 0, 2]);
        assert_eq!(
            store.handle_request(&req).unwrap(),
            build_frame(1, 0x81, &[2])
        );

        // 05 非法值 -> 0x03；地址越界 -> 0x02
        let req = build_frame(1, 5, &[0, 0, 0x12, 0x34]);
        assert_eq!(
            store.handle_request(&req).unwrap(),
            build_frame(1, 0x85, &[3])
        );
        let req = build_frame(1, 5, &[0x01, 0x00, 0xFF, 0x00]);
        assert_eq!(
            store.handle_request(&req).unwrap(),
            build_frame(1, 0x85, &[2])
        );

        // 06 地址越界 -> 0x02
        let req = build_frame(1, 6, &[0x01, 0x00, 0, 1]);
        assert_eq!(
            store.handle_request(&req).unwrap(),
            build_frame(1, 0x86, &[2])
        );

        // 0F byte_count 不匹配、数量越界 -> 0x03
        let req = build_frame(1, 0x0F, &[0, 0, 0, 9, 1, 0x01]);
        assert_eq!(
            store.handle_request(&req).unwrap(),
            build_frame(1, 0x8F, &[3])
        );
        let req = build_frame(1, 0x0F, &[0, 0, 0x07, 0xB1, 1, 0x03]);
        assert_eq!(
            store.handle_request(&req).unwrap(),
            build_frame(1, 0x8F, &[3])
        );
        // 10 byte_count 不匹配、数量越界 -> 0x03
        let req = build_frame(1, 0x10, &[0, 0, 0, 1, 4, 0, 1]);
        assert_eq!(
            store.handle_request(&req).unwrap(),
            build_frame(1, 0x90, &[3])
        );
        let req = build_frame(1, 0x10, &[0, 0, 0, 124, 248]);
        assert_eq!(
            store.handle_request(&req).unwrap(),
            build_frame(1, 0x90, &[3])
        );

        // 0F/10 批量写地址越界 -> 0x02
        let req = build_frame(1, 0x0F, &[0, 0xFF, 0, 2, 1, 0x03]);
        assert_eq!(
            store.handle_request(&req).unwrap(),
            build_frame(1, 0x8F, &[2])
        );
        let req = build_frame(1, 0x10, &[0, 0xFF, 0, 2, 4, 0, 1, 0, 2]);
        assert_eq!(
            store.handle_request(&req).unwrap(),
            build_frame(1, 0x90, &[2])
        );
    }

    #[test]
    fn slave_ignores_bad_crc_broadcast_and_short_frames() {
        let mut store = SlaveStore::default();
        let mut bad_crc = build_frame(1, 3, &[0, 0, 0, 1]);
        *bad_crc.last_mut().unwrap() ^= 0xFF;
        assert!(store.handle_request(&bad_crc).is_none());
        assert!(store.handle_request(&[1, 3, 0]).is_none());

        // 广播写请求不响应但会修改数据；广播读请求不响应
        let broadcast = build_frame(0, 6, &[0, 0, 0, 9]);
        assert!(store.handle_request(&broadcast).is_none());
        assert_eq!(store.registers[0], 9);
        let read = build_frame(0, 3, &[0, 0, 0, 1]);
        assert!(store.handle_request(&read).is_none());
    }

    #[test]
    fn parse_table_entries_valid_and_invalid() {
        let entries = parse_table_entries("1 3 0 10\n\n2,1,0x0010,8\n3 4 0xFFFF 1\n").unwrap();
        assert_eq!(entries.len(), 3);
        assert_eq!(
            (entries[0].addr, entries[0].fc, entries[0].start, entries[0].quantity),
            (1, 3, 0, 10)
        );
        assert_eq!(
            (entries[1].addr, entries[1].fc, entries[1].start, entries[1].quantity),
            (2, 1, 0x10, 8)
        );
        assert_eq!(
            (entries[2].addr, entries[2].fc, entries[2].start, entries[2].quantity),
            (3, 4, 0xFFFF, 1)
        );
        // 0x 功能码
        let entries = parse_table_entries("1 0x03 0 2").unwrap();
        assert_eq!(entries[0].fc, 3);
        assert!(parse_table_entries("").unwrap().is_empty());

        // 各类非法输入都带行号
        for (text, needle) in [
            ("1 3 0", "第 1 行"),
            ("0 3 0 1", "第 1 行"),
            ("248 3 0 1", "第 1 行"),
            ("1 5 0 1", "第 1 行"),
            ("1 3 0 0", "第 1 行"),
            ("1 3 0 126", "第 1 行"),
            ("1 1 0 2001", "第 1 行"),
            ("1 3 65536 1", "第 1 行"),
            ("1 3 abc 1", "第 1 行"),
            ("1 3 0 1\n2 2 0 0", "第 2 行"),
        ] {
            let err = parse_table_entries(text).unwrap_err();
            assert!(err.contains(needle), "{text:?} -> {err}");
        }
    }

    #[test]
    fn build_read_request_builds_and_validates() {
        let entry = ModbusTableEntry {
            addr: 1,
            fc: 3,
            start: 0,
            quantity: 10,
        };
        assert_eq!(build_read_request(&entry).unwrap(), vec![0x01, 0x03, 0, 0, 0, 10, 0xC5, 0xCD]);

        let coil = ModbusTableEntry {
            addr: 2,
            fc: 1,
            start: 0x10,
            quantity: 8,
        };
        assert_eq!(
            build_read_request(&coil).unwrap(),
            build_frame(2, 1, &[0, 0x10, 0, 8])
        );

        let bad_fc = ModbusTableEntry { fc: 5, ..entry.clone() };
        assert!(build_read_request(&bad_fc).is_err());
        let bad_addr = ModbusTableEntry { addr: 0, ..entry.clone() };
        assert!(build_read_request(&bad_addr).is_err());
        let bad_qty = ModbusTableEntry { quantity: 126, ..entry };
        assert!(build_read_request(&bad_qty).is_err());
    }

    #[test]
    fn decode_table_responses() {
        // 线圈：LSB 在前，数量 10 -> 2 字节
        let coils = ModbusTableEntry {
            addr: 1,
            fc: 1,
            start: 0,
            quantity: 10,
        };
        let resp = build_frame(1, 1, &[2, 0b0000_0101, 0b0000_0001]);
        assert_eq!(
            decode_table_response(&coils, &resp).unwrap(),
            vec!["1", "0", "1", "0", "0", "0", "0", "0", "1", "0"]
        );

        // 离散输入
        let inputs = ModbusTableEntry { fc: 2, ..coils.clone() };
        let resp = build_frame(1, 2, &[2, 0b1000_0000, 0b0000_0001]);
        let values = decode_table_response(&inputs, &resp).unwrap();
        assert_eq!(values.len(), 10);
        assert_eq!(&values[..2], &["0", "0"]);
        assert_eq!(values[7], "1");
        assert_eq!(values[8], "1");

        // 保持/输入寄存器：大端 u16 -> 0xXXXX
        let regs = ModbusTableEntry {
            addr: 1,
            fc: 3,
            start: 0,
            quantity: 2,
        };
        let resp = build_frame(1, 3, &[4, 0x00, 0x2A, 0x12, 0x34]);
        assert_eq!(
            decode_table_response(&regs, &resp).unwrap(),
            vec!["0x002A", "0x1234"]
        );
        let input_regs = ModbusTableEntry {
            fc: 4,
            quantity: 1,
            ..regs.clone()
        };
        let resp = build_frame(1, 4, &[2, 0, 7]);
        assert_eq!(decode_table_response(&input_regs, &resp).unwrap(), vec!["0x0007"]);

        // 异常响应
        let exc = build_frame(1, 0x83, &[2]);
        let err = decode_table_response(&regs, &exc).unwrap_err();
        assert!(err.contains("异常码 2") && err.contains("非法数据地址"), "{err}");

        // CRC 错误、功能码不匹配、字节数不匹配
        let mut bad_crc = build_frame(1, 3, &[2, 0, 7]);
        *bad_crc.last_mut().unwrap() ^= 0xFF;
        assert!(decode_table_response(&regs, &bad_crc).is_err());
        let mismatched = build_frame(1, 4, &[2, 0, 7]);
        assert!(decode_table_response(&regs, &mismatched).is_err());
        let short = build_frame(1, 3, &[2, 0, 7]);
        assert!(decode_table_response(&regs, &short).is_err());
        let wrong_len = build_frame(1, 1, &[1, 0b1010_1010]);
        assert!(decode_table_response(&coils, &wrong_len).is_err());
    }
}
