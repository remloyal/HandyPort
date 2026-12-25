//! 发送模板 Lua 脚本：执行脚本并收集 send() 输出与返回值。

use std::cell::RefCell;
use std::rc::Rc;

use chrono::{Local, TimeZone};
use mlua::{Lua, Value};

pub struct TemplateVars {
    pub count: u64,
    pub now_ms: i64,
}

/// 执行模板脚本：send(...) 输出在前，返回值（字符串/数字或字符串表）追加在后。
pub fn run_template_script(source: &str, vars: &TemplateVars) -> Result<Vec<String>, String> {
    let lua = Lua::new();
    let (date, time, datetime) = match Local.timestamp_millis_opt(vars.now_ms).single() {
        Some(dt) => (
            dt.format("%Y-%m-%d").to_string(),
            dt.format("%H:%M:%S").to_string(),
            dt.format("%Y-%m-%d %H:%M:%S").to_string(),
        ),
        None => (String::new(), String::new(), String::new()),
    };
    {
        let globals = lua.globals();
        globals
            .set("count", vars.count)
            .map_err(|e| e.to_string())?;
        globals.set("date", date).map_err(|e| e.to_string())?;
        globals.set("time", time).map_err(|e| e.to_string())?;
        globals
            .set("datetime", datetime)
            .map_err(|e| e.to_string())?;
        globals
            .set("timestamp", vars.now_ms.div_euclid(1000))
            .map_err(|e| e.to_string())?;
        globals.set("ms", vars.now_ms).map_err(|e| e.to_string())?;
    }

    let outputs: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
    let send_buf = outputs.clone();
    let send_fn = lua
        .create_function(move |_, value: Value| {
            if let Some(text) = lua_text(value) {
                send_buf.borrow_mut().push(text);
            }
            Ok(())
        })
        .map_err(|e| e.to_string())?;
    lua.globals()
        .set("send", send_fn)
        .map_err(|e| e.to_string())?;
    let log_fn = lua
        .create_function(|_, _: Value| Ok(()))
        .map_err(|e| e.to_string())?;
    lua.globals()
        .set("log", log_fn)
        .map_err(|e| e.to_string())?;

    let result: Value = lua.load(source).eval().map_err(|e| e.to_string())?;
    match result {
        Value::Nil => {}
        Value::Table(table) => {
            let len = table.raw_len();
            for index in 1..=len {
                let item: Value = table.get(index).map_err(|e| e.to_string())?;
                if let Some(text) = lua_text(item) {
                    outputs.borrow_mut().push(text);
                }
            }
        }
        other => {
            if let Some(text) = lua_text(other) {
                outputs.borrow_mut().push(text);
            }
        }
    }
    Ok(outputs.borrow().clone())
}

/// 把 Lua 字符串或数字转成文本，其他类型忽略。
fn lua_text(value: Value) -> Option<String> {
    match value {
        Value::String(text) => Some(text.to_string_lossy()),
        Value::Integer(n) => Some(n.to_string()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{Local, TimeZone};

    fn fixed_vars(count: u64) -> TemplateVars {
        let dt = Local
            .with_ymd_and_hms(2026, 12, 25, 8, 9, 10)
            .single()
            .unwrap();
        TemplateVars {
            count,
            now_ms: dt.timestamp_millis() + 123,
        }
    }

    #[test]
    fn send_and_return_outputs_are_collected() {
        let vars = TemplateVars {
            count: 0,
            now_ms: 0,
        };
        let out = run_template_script(r#"send("AT") return "OK""#, &vars).unwrap();
        assert_eq!(out, vec!["AT", "OK"]);
    }

    #[test]
    fn count_global_drives_loop() {
        let vars = TemplateVars {
            count: 3,
            now_ms: 0,
        };
        let out = run_template_script(
            r#"for i = 1, count do send("N" .. i) end return "done""#,
            &vars,
        )
        .unwrap();
        assert_eq!(out, vec!["N1", "N2", "N3", "done"]);
    }

    #[test]
    fn invalid_syntax_returns_error() {
        let vars = TemplateVars {
            count: 0,
            now_ms: 0,
        };
        let err = run_template_script("function (", &vars).unwrap_err();
        assert!(!err.is_empty());
    }

    #[test]
    fn date_time_and_timestamp_globals_are_set() {
        let vars = fixed_vars(7);
        let out = run_template_script(
            r#"return string.format("%s|%s|%s|%d|%d|%d", date, time, datetime, timestamp, ms, count)"#,
            &vars,
        )
        .unwrap();
        assert_eq!(out.len(), 1);
        let parts: Vec<&str> = out[0].split('|').collect();
        assert_eq!(parts[0], "2026-12-25");
        assert_eq!(parts[1], "08:09:10");
        assert_eq!(parts[2], "2026-12-25 08:09:10");
        assert_eq!(parts[3], vars.now_ms.div_euclid(1000).to_string());
        assert_eq!(parts[4], vars.now_ms.to_string());
        assert_eq!(parts[5], "7");
    }

    #[test]
    fn return_table_and_numbers_are_collected() {
        let vars = TemplateVars {
            count: 0,
            now_ms: 0,
        };
        let out = run_template_script(r#"return {"A", "B", 3}"#, &vars).unwrap();
        assert_eq!(out, vec!["A", "B", "3"]);
        let out = run_template_script("return 42", &vars).unwrap();
        assert_eq!(out, vec!["42"]);
    }
}
