use super::*;

/// 判断一条自动应答规则是否匹配接收文本。
pub(crate) fn auto_reply_matches(
    rule: &AutoReplyRule,
    compiled: Option<&Regex>,
    text: &str,
) -> bool {
    if rule.pattern.is_empty() {
        return false;
    }
    match compiled {
        Some(regex) => regex.is_match(text),
        None => text
            .to_lowercase()
            .contains(&rule.pattern.to_lowercase()),
    }
}

impl Session {
    /// 编译自动应答规则（`re:` 前缀按正则解析），并重置运行时状态。
    pub fn apply_auto_reply_rules(&mut self) {
        let mut compiled = Vec::with_capacity(self.auto_reply_rules.len());
        let mut error = None;
        for rule in &self.auto_reply_rules {
            match rule.pattern.strip_prefix("re:") {
                Some(pattern) => match Regex::new(pattern) {
                    Ok(regex) => compiled.push(Some(regex)),
                    Err(e) => {
                        if error.is_none() {
                            error = Some(format!("自动应答正则错误: {e}"));
                        }
                        compiled.push(None);
                    }
                },
                None => compiled.push(None),
            }
        }
        self.auto_reply_compiled = compiled;
        self.auto_reply_error = error;
        self.auto_reply_last = vec![None; self.auto_reply_rules.len()];
        self.auto_reply_queue.clear();
    }

    /// 收到数据时检查自动应答规则，匹配的回复进入发送队列（按规则延迟发送）。
    pub(crate) fn auto_reply_check(&mut self, bytes: &[u8]) {
        if !self.auto_reply || self.auto_reply_rules.is_empty() {
            return;
        }
        let display_bytes = if self.kind == Kind::Hid && self.hid.trim_padding {
            trim_hid_padding(bytes)
        } else {
            bytes
        };
        let text = decode_text(display_bytes, self.encoding);
        if text.is_empty() {
            return;
        }
        let rules = self.auto_reply_rules.clone();
        let now = Instant::now();
        // 同一规则短时间只触发一次，避免分片接收或回显造成连续重复应答
        let cooldown = Duration::from_millis(300);
        for (index, rule) in rules.iter().enumerate() {
            if !rule.enabled || rule.reply.is_empty() {
                continue;
            }
            if self.auto_reply_last.get(index).copied().flatten().is_some_and(|at| {
                now.duration_since(at) < cooldown
            }) {
                continue;
            }
            let compiled = self.auto_reply_compiled.get(index).and_then(|r| r.as_ref());
            if !auto_reply_matches(rule, compiled, &text) {
                continue;
            }
            let data = if rule.hex {
                match parse_hex(&rule.reply) {
                    Ok(bytes) if !bytes.is_empty() => bytes,
                    Ok(_) => continue,
                    Err(e) => {
                        self.toast = Some(format!("自动应答 HEX 解析失败: {e}"));
                        continue;
                    }
                }
            } else {
                let mut data = encode_text(&rule.reply, self.encoding);
                match self.line_ending {
                    LineEnding::None => {}
                    LineEnding::CrLf => data.extend_from_slice(b"\r\n"),
                    LineEnding::Lf => data.push(b'\n'),
                    LineEnding::Cr => data.push(b'\r'),
                }
                if data.is_empty() {
                    continue;
                }
                data
            };
            if self.auto_reply_last.len() <= index {
                self.auto_reply_last.resize(index + 1, None);
            }
            self.auto_reply_last[index] = Some(now);
            let at = now + Duration::from_millis(rule.delay_ms as u64);
            self.auto_reply_queue.push_back((at, data));
        }
    }

    /// 驱动自动应答队列；返回 (距离下次发送的时间, 本帧是否已发送)。
    pub fn auto_reply_tick(&mut self) -> Option<(Duration, bool)> {
        let Some(&(first_at, _)) = self.auto_reply_queue.front() else {
            return None;
        };
        let now = Instant::now();
        if now < first_at {
            return Some((first_at - now, false));
        }
        let mut sent = false;
        while let Some(&(at, _)) = self.auto_reply_queue.front() {
            if now < at {
                break;
            }
            let Some((_, data)) = self.auto_reply_queue.pop_front() else {
                break;
            };
            if self.send_bytes(data) {
                sent = true;
            }
        }
        match self.auto_reply_queue.front() {
            Some(&(at, _)) => Some((at.saturating_duration_since(now), sent)),
            None => Some((Duration::ZERO, sent)),
        }
    }
}
