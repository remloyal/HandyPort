use super::*;

impl Session {
    pub(crate) fn build_payload(&self) -> Result<Vec<u8>, String> {
        self.build_payload_from(&self.send_text)
    }

    pub(crate) fn build_payload_from(&self, text: &str) -> Result<Vec<u8>, String> {
        let mut data = if self.send_hex {
            parse_hex(text)?
        } else {
            encode_text(text, self.encoding)
        };
        match self.line_ending {
            LineEnding::None => {}
            LineEnding::CrLf => data.extend_from_slice(b"\r\n"),
            LineEnding::Lf => data.push(b'\n'),
            LineEnding::Cr => data.push(b'\r'),
        }
        if data.is_empty() {
            return Err("发送内容为空".to_string());
        }
        Ok(data)
    }

    /// 发送单行输入框的内容；成功提交给后台线程返回 true。
    pub fn send_current(&mut self) -> bool {
        match self.build_payload() {
            Ok(data) => {
                self.send_error = None;
                self.send_bytes(data)
            }
            Err(e) => {
                self.send_error = Some(e);
                false
            }
        }
    }

    /// 批量文本框中的非空行（去掉首尾空白）。
    pub fn batch_lines(&self) -> Vec<String> {
        self.batch_text
            .lines()
            .map(|line| line.trim().to_string())
            .filter(|line| !line.is_empty())
            .collect()
    }

    /// 把批量文本各行加入发送队列（按 batch_delay_ms 间隔逐条发送），返回条数。
    pub fn queue_batch(&mut self) -> Result<usize, String> {
        let lines = self.batch_lines();
        if lines.is_empty() {
            return Err("批量内容为空".to_string());
        }
        if !self.is_open() {
            return Err("设备未打开".to_string());
        }
        // 预先校验每行内容（HEX 模式下格式错误立即报错）
        for line in &lines {
            if let Err(e) = self.build_payload_from(line) {
                self.send_error = Some(e.clone());
                return Err(e);
            }
        }
        let count = lines.len();
        self.batch_queue = lines.into_iter().collect();
        self.batch_next = Some(Instant::now());
        self.send_error = None;
        Ok(count)
    }

    pub fn cancel_batch(&mut self) {
        self.batch_queue.clear();
        self.batch_next = None;
    }

    pub fn batch_queue_len(&self) -> usize {
        self.batch_queue.len()
    }

    /// 驱动批量发送队列；返回 (距离下次发送的时间, 本帧是否已发送)。
    pub fn batch_tick(&mut self) -> Option<(Duration, bool)> {
        let next = self.batch_next?;
        if self.batch_queue.is_empty() {
            self.batch_next = None;
            return None;
        }
        let now = Instant::now();
        if now < next {
            return Some((next - now, false));
        }
        let mut sent_any = false;
        loop {
            let Some(line) = self.batch_queue.pop_front() else {
                break;
            };
            match self.build_payload_from(&line) {
                Ok(data) => {
                    if !self.send_bytes(data) {
                        self.batch_queue.clear();
                        self.batch_next = None;
                        return Some((Duration::ZERO, sent_any));
                    }
                    sent_any = true;
                }
                Err(e) => {
                    self.send_error = Some(e);
                    self.batch_queue.clear();
                    self.batch_next = None;
                    return Some((Duration::ZERO, sent_any));
                }
            }
            if self.batch_delay_ms == 0 {
                // 无间隔时一次发完剩余行
                continue;
            }
            break;
        }
        if self.batch_queue.is_empty() {
            self.batch_next = None;
            return Some((Duration::ZERO, sent_any));
        }
        let delay = Duration::from_millis(self.batch_delay_ms as u64);
        self.batch_next = Some(Instant::now() + delay);
        Some((delay, sent_any))
    }

    /// 把模板行加入发送队列：(已展开文本, 发送前等待毫秒, 重复次数)。
    pub fn queue_template_items(
        &mut self,
        items: &[(String, u32, u32)],
    ) -> Result<usize, String> {
        if !self.is_open() {
            return Err("设备未打开".to_string());
        }
        let mut jobs: VecDeque<(u32, Vec<u8>)> = VecDeque::new();
        for (text, delay_ms, repeat) in items {
            let data = self.build_payload_from(text)?;
            for _ in 0..(*repeat).max(1) {
                jobs.push_back((*delay_ms, data.clone()));
            }
        }
        if jobs.is_empty() {
            return Err("模板没有可发送的内容".to_string());
        }
        let count = jobs.len();
        let first_delay = jobs.front().map(|(delay, _)| *delay).unwrap_or(0);
        self.template_queue = jobs;
        self.template_next = Some(Instant::now() + Duration::from_millis(first_delay as u64));
        self.send_error = None;
        Ok(count)
    }

    pub fn cancel_template_queue(&mut self) {
        self.template_queue.clear();
        self.template_next = None;
    }

    pub fn template_queue_len(&self) -> usize {
        self.template_queue.len()
    }

    /// 驱动模板发送队列；返回 (距离下次发送的时间, 本帧是否已发送)。
    pub fn template_tick(&mut self) -> Option<(Duration, bool)> {
        if self.template_queue.is_empty() {
            self.template_next = None;
            return None;
        }
        let next = self.template_next?;
        let now = Instant::now();
        if now < next {
            return Some((next - now, false));
        }
        let (_, data) = self.template_queue.pop_front()?;
        if !self.send_bytes(data) {
            self.template_queue.clear();
            self.template_next = None;
            return Some((Duration::ZERO, false));
        }
        if let Some((delay_ms, _)) = self.template_queue.front() {
            let delay = Duration::from_millis(*delay_ms as u64);
            self.template_next = Some(now + delay);
            Some((delay, true))
        } else {
            self.template_next = None;
            Some((Duration::ZERO, true))
        }
    }

    /// 把本地文件按传输分块加入发送队列。
    pub fn queue_file(&mut self, name: &str, data: Vec<u8>) -> Result<usize, String> {
        if !self.is_open() {
            return Err("设备未打开".to_string());
        }
        if data.is_empty() {
            return Err("文件为空".to_string());
        }
        let chunk_size = match self.kind {
            Kind::Hid => self
                .hid_info
                .as_ref()
                .and_then(|info| info.output_report_len(self.hid.report_id))
                .map(|len| len.saturating_sub(1))
                .unwrap_or(64)
                .max(1),
            Kind::Com | Kind::Net => 1024,
        };
        let total = data.len();
        let chunks: VecDeque<Vec<u8>> = data
            .chunks(chunk_size)
            .map(|chunk| chunk.to_vec())
            .collect();
        let count = chunks.len();
        self.file_queue = chunks;
        self.file_next = Some(Instant::now());
        self.file_sending_name = Some(name.to_string());
        self.push_note(
            format!("开始发送文件 {name}（{total} 字节，分 {count} 包）"),
            EntryKind::Note,
        );
        Ok(count)
    }

    pub fn cancel_file(&mut self) {
        if self.file_sending_name.is_some() {
            self.push_note("已取消文件发送", EntryKind::Note);
        }
        self.file_queue.clear();
        self.file_next = None;
        self.file_sending_name = None;
    }

    pub fn file_queue_len(&self) -> usize {
        self.file_queue.len()
    }

    pub(crate) fn send_chunk_raw(&mut self, data: Vec<u8>) -> bool {
        if !self.is_open() {
            return false;
        }
        let Some(tx) = &self.cmd_tx else {
            return false;
        };
        if tx.send(WorkerCmd::Write(data.clone())).is_err() {
            return false;
        }
        self.tx_bytes += data.len() as u64;
        true
    }

    /// 驱动文件发送队列；返回 (距离下次发送的时间, 本帧是否已发送)。
    pub fn file_tick(&mut self) -> Option<(Duration, bool)> {
        let next = self.file_next?;
        if self.file_queue.is_empty() {
            self.file_next = None;
            self.file_sending_name = None;
            return None;
        }
        let now = Instant::now();
        if now < next {
            return Some((next - now, false));
        }
        let Some(chunk) = self.file_queue.pop_front() else {
            return None;
        };
        if !self.send_chunk_raw(chunk) {
            self.file_queue.clear();
            self.file_next = None;
            self.file_sending_name = None;
            self.push_note("文件发送失败：连接已断开", EntryKind::Error);
            return None;
        }
        if self.file_queue.is_empty() {
            let name = self
                .file_sending_name
                .take()
                .unwrap_or_else(|| "文件".to_string());
            self.file_next = None;
            self.push_note(format!("文件发送完成: {name}"), EntryKind::Note);
            return Some((Duration::ZERO, true));
        }
        let delay = Duration::from_millis(5);
        self.file_next = Some(Instant::now() + delay);
        Some((delay, true))
    }

    /// 发送原始字节，成功提交给后台线程返回 true。
    pub fn send_bytes(&mut self, mut data: Vec<u8>) -> bool {
        if !self.is_open() {
            self.send_error = Some("设备未打开".to_string());
            return false;
        }
        if let Some(result) = self.run_before_send_script(&data) {
            match result {
                Ok(Some(replaced)) => data = replaced,
                Ok(None) => {}
                Err(e) => {
                    self.send_error = Some(e.clone());
                    self.toast = Some(e.clone());
                    self.push_note(e, EntryKind::Error);
                    return false;
                }
            }
        }
        if data.is_empty() {
            self.send_error = Some("发送内容为空".to_string());
            return false;
        }
        let Some(tx) = &self.cmd_tx else {
            self.send_error = Some("连接已断开".to_string());
            return false;
        };
        if tx.send(WorkerCmd::Write(data.clone())).is_err() {
            self.send_error = Some("发送失败：连接已断开".to_string());
            return false;
        }
        self.tx_bytes += data.len() as u64;
        let report_id = if self.kind == Kind::Hid
            && self.hid_info.as_ref().is_some_and(|info| info.numbered)
        {
            Some(self.hid.report_id)
        } else {
            None
        };
        self.push_entry(EntryKind::Tx, data.clone(), report_id);
        if self.protocol == Protocol::ModbusRtu {
            for frame in self.modbus_tx.push(&data) {
                self.push_note(format!("Modbus 请求: {}", frame.summary), EntryKind::Note);
            }
        }
        true
    }

    /// 驱动循环发送；批量模式下按间隔逐条轮发批量文本。返回 (距离下次发送的时间, 本帧是否已发送)。
    pub fn loop_send_tick(&mut self) -> Option<(Duration, bool)> {
        if !self.loop_send || !self.is_open() || self.auto_interval_ms == 0 {
            self.next_auto = None;
            return None;
        }
        let interval = Duration::from_millis(self.auto_interval_ms.max(10) as u64);
        let now = Instant::now();
        match self.next_auto {
            None => {
                self.next_auto = Some(now + interval);
                Some((interval, false))
            }
            Some(next) if now >= next => {
                if self.batch_mode {
                    let lines = self.batch_lines();
                    if !lines.is_empty() {
                        let index = self.batch_index % lines.len();
                        if let Ok(data) = self.build_payload_from(&lines[index]) {
                            self.send_bytes(data);
                        }
                        self.batch_index = (index + 1) % lines.len();
                    }
                } else {
                    self.send_current();
                }
                let mut next_at = next + interval;
                if next_at <= now {
                    next_at = now + interval;
                }
                self.next_auto = Some(next_at);
                Some((next_at.saturating_duration_since(now), true))
            }
            Some(next) => Some((next.saturating_duration_since(now), false)),
        }
    }

    pub fn reset_modbus_poll(&mut self) {
        self.modbus_poll_next = None;
    }

    /// Modbus 循环读取：按 modbus_build 组帧并定时发送。返回 (距离下次发送的时间, 本帧是否已发送)。
    pub fn modbus_poll_tick(&mut self) -> Option<(Duration, bool)> {
        if !self.modbus_poll
            || !self.is_open()
            || self.modbus_poll_ms == 0
            || self.protocol != Protocol::ModbusRtu
        {
            self.modbus_poll_next = None;
            return None;
        }
        let interval = Duration::from_millis(self.modbus_poll_ms.max(20) as u64);
        let now = Instant::now();
        match self.modbus_poll_next {
            None => {
                self.modbus_poll_next = Some(now + interval);
                Some((interval, false))
            }
            Some(next) if now >= next => match self.modbus_build.build() {
                Ok(frame) => {
                    self.send_bytes(frame);
                    let mut next_at = next + interval;
                    if next_at <= now {
                        next_at = now + interval;
                    }
                    self.modbus_poll_next = Some(next_at);
                    Some((next_at.saturating_duration_since(now), true))
                }
                Err(e) => {
                    self.modbus_build.error = Some(e);
                    self.modbus_poll = false;
                    self.modbus_poll_next = None;
                    None
                }
            },
            Some(next) => Some((next.saturating_duration_since(now), false)),
        }
    }

    /// 驱动 Modbus 批量轮询表；返回 (距离下次发送的时间, 本帧是否已发送/更新)。
    pub fn modbus_table_tick(&mut self) -> Option<(Duration, bool)> {
        if !self.modbus_table_poll
            || !self.is_open()
            || self.protocol != Protocol::ModbusRtu
            || self.modbus_slave
            || self.modbus_table_entries.is_empty()
        {
            self.modbus_table_next = None;
            self.modbus_table_pending = None;
            return None;
        }
        let interval = Duration::from_millis(self.modbus_table_ms.max(50) as u64);
        let now = Instant::now();
        let next = match self.modbus_table_next {
            None => {
                self.modbus_table_next = Some(now + interval);
                return Some((interval, false));
            }
            Some(next) => next,
        };
        if now < next {
            return Some((next - now, false));
        }
        let index = self.modbus_table_index % self.modbus_table_entries.len();
        let entry = self.modbus_table_entries[index].clone();
        match build_read_request(&entry) {
            Ok(frame) => {
                self.send_bytes(frame);
                self.modbus_table_pending = Some(index);
            }
            Err(e) => {
                if let Some(status) = self.modbus_table_status.get_mut(index) {
                    *status = e;
                }
            }
        }
        self.modbus_table_index = (index + 1) % self.modbus_table_entries.len();
        self.modbus_table_next = Some(now + interval);
        Some((interval, true))
    }
}
