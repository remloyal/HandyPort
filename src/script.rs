//! Lua 脚本钩子：在接收/发送数据时执行用户脚本。

use std::cell::RefCell;
use std::rc::Rc;

use mlua::{Function, Lua, Table, Value};

pub const SCRIPT_EXAMPLE: &str = r#"-- 收到数据时调用：返回字符串替换接收内容，返回 nil 保持原样
function _after_receive(data)
    -- log("收到 " .. #data .. " 字节")
    return data
end

-- 发送前调用：返回字符串替换待发送内容，返回 nil 保持原样
function _before_send(data)
    return data
end"#;

/// 脚本执行后产生的动作（在接收钩子中可用 log/send）。
#[derive(Debug, Default)]
pub struct ScriptActions {
    pub sends: Vec<Vec<u8>>,
    pub notes: Vec<String>,
}

pub struct ScriptEngine {
    lua: Lua,
}

impl ScriptEngine {
    pub fn new(source: &str) -> Result<Self, String> {
        let lua = Lua::new();
        lua.load(source).exec().map_err(|e| e.to_string())?;
        Ok(Self { lua })
    }

    /// 执行 `_after_receive(data)`：若返回字符串则替换 `data`，并收集 log/send 动作。
    pub fn after_receive(&self, data: &mut Vec<u8>) -> Result<ScriptActions, String> {
        let Some(func) = self.hook("_after_receive")? else {
            return Ok(ScriptActions::default());
        };
        let sends: Rc<RefCell<Vec<Vec<u8>>>> = Rc::new(RefCell::new(Vec::new()));
        let notes: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));

        let send_buf = sends.clone();
        let send_fn = self
            .lua
            .create_function(move |_, value: Value| {
                if let Some(bytes) = lua_value_bytes(value) {
                    send_buf.borrow_mut().push(bytes);
                }
                Ok(())
            })
            .map_err(|e| e.to_string())?;
        self.lua
            .globals()
            .set("send", send_fn)
            .map_err(|e| e.to_string())?;

        let note_buf = notes.clone();
        let log_fn = self
            .lua
            .create_function(move |_, text: String| {
                note_buf.borrow_mut().push(text);
                Ok(())
            })
            .map_err(|e| e.to_string())?;
        self.lua
            .globals()
            .set("log", log_fn)
            .map_err(|e| e.to_string())?;

        let arg = self.lua.create_string(&*data).map_err(|e| e.to_string())?;
        let ret: Value = func.call(arg).map_err(|e| e.to_string())?;
        if let Some(replaced) = lua_value_bytes(ret) {
            *data = replaced;
        }
        Ok(ScriptActions {
            sends: sends.borrow().clone(),
            notes: notes.borrow().clone(),
        })
    }

    /// 执行 `_before_send(data)`：若返回字符串则作为实际发送字节。
    pub fn before_send(&self, data: &[u8]) -> Result<Option<Vec<u8>>, String> {
        let Some(func) = self.hook("_before_send")? else {
            return Ok(None);
        };
        let arg = self.lua.create_string(data).map_err(|e| e.to_string())?;
        let ret: Value = func.call(arg).map_err(|e| e.to_string())?;
        match ret {
            Value::Nil => Ok(None),
            other => lua_value_bytes(other)
                .map(Some)
                .ok_or_else(|| "_before_send 必须返回 string 或 nil".to_string()),
        }
    }

    fn hook(&self, name: &str) -> Result<Option<Function>, String> {
        let value: Value = self.lua.globals().get(name).map_err(|e| e.to_string())?;
        match value {
            Value::Nil => Ok(None),
            Value::Function(func) => Ok(Some(func)),
            _ => Err(format!("{name} 不是函数")),
        }
    }
}

/// 把 Lua 字符串或字节数组表转换为字节；其他类型返回 None。
fn lua_value_bytes(value: Value) -> Option<Vec<u8>> {
    match value {
        Value::String(text) => Some(text.as_bytes().to_vec()),
        Value::Table(table) => table_bytes(&table),
        _ => None,
    }
}

fn table_bytes(table: &Table) -> Option<Vec<u8>> {
    let len = table.raw_len();
    if len == 0 {
        return None;
    }
    let mut out = Vec::with_capacity(len);
    for index in 1..=len {
        let byte: i64 = table.get(index).ok()?;
        out.push(byte as u8);
    }
    Some(out)
}
