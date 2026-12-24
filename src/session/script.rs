use super::*;

use crate::script::{ScriptActions, ScriptEngine};

impl Session {
    /// 编译当前 Lua 脚本；语法错误会保留在 `script_error` 中。
    pub fn apply_script(&mut self) {
        if self.script_source.trim().is_empty() {
            self.script_engine = None;
            self.script_error = None;
            return;
        }
        match ScriptEngine::new(&self.script_source) {
            Ok(engine) => {
                self.script_engine = Some(engine);
                self.script_error = None;
            }
            Err(e) => {
                self.script_engine = None;
                self.script_error = Some(format!("脚本错误: {e}"));
            }
        }
    }

    pub(crate) fn run_after_receive_script(
        &mut self,
        bytes: &mut Vec<u8>,
    ) -> Option<ScriptActions> {
        if !self.script_enabled {
            return None;
        }
        let engine = self.script_engine.as_ref()?;
        match engine.after_receive(bytes) {
            Ok(actions) => Some(actions),
            Err(e) => {
                let message = format!("脚本 _after_receive 错误: {e}");
                self.script_error = Some(message.clone());
                self.toast = Some(message.clone());
                self.push_note(message, EntryKind::Error);
                None
            }
        }
    }

    pub(crate) fn finish_script_actions(&mut self, actions: Option<ScriptActions>) {
        let Some(actions) = actions else {
            return;
        };
        for note in actions.notes {
            self.push_note(note, EntryKind::Note);
        }
        for data in actions.sends {
            self.send_bytes(data);
        }
    }

    /// 发送前执行 `_before_send`；未启用或未定义钩子返回 None。
    pub(crate) fn run_before_send_script(
        &mut self,
        data: &[u8],
    ) -> Option<Result<Option<Vec<u8>>, String>> {
        if !self.script_enabled {
            return None;
        }
        let engine = self.script_engine.as_ref()?;
        Some(
            engine
                .before_send(data)
                .map_err(|e| format!("脚本 _before_send 错误: {e}")),
        )
    }
}
