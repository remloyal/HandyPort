use cpui::Ui;

use crate::i18n::tr;
use crate::session::{Kind, Protocol, Session};
use crate::storage::{ConfigTemplate, QuickCommand, SessionState, save_config_templates};

fn template_summary(template: &ConfigTemplate) -> String {
    let protocol = match template.state.protocol {
        Protocol::Raw => tr("原始数据", "Raw"),
        Protocol::ModbusRtu => "Modbus RTU",
        Protocol::Custom => tr("自定义解析", "Custom Parse"),
    };
    let kind = match template.state.kind {
        Kind::Com => tr("串口", "COM"),
        Kind::Net => tr("网络", "Network"),
        Kind::Hid => "HID",
    };
    let base = format!("{protocol} · {kind}");
    if template.commands.is_empty() {
        base
    } else {
        format!(
            "{base} · {}{}",
            template.commands.len(),
            tr(" 条命令", " cmds")
        )
    }
}

/// 解析编辑框中的快捷命令：`分组/名称=内容`（分组可省略）。
fn parse_edit_commands(text: &str) -> Vec<QuickCommand> {
    text.lines()
        .filter_map(|line| {
            let (left, payload) = line.split_once('=')?;
            let (group, name) = match left.split_once('/') {
                Some((group, name)) => (group.trim(), name.trim()),
                None => ("", left.trim()),
            };
            if name.is_empty() {
                return None;
            }
            Some(QuickCommand {
                group: group.to_string(),
                name: name.to_string(),
                payload: payload.trim().to_string(),
            })
        })
        .collect()
}

/// 快捷命令转编辑文本：分组非空时写成 `分组/名称=内容`。
fn format_edit_commands(commands: &[QuickCommand]) -> String {
    commands
        .iter()
        .map(|command| {
            if command.group.is_empty() {
                format!("{}={}", command.name, command.payload)
            } else {
                format!("{}/{}={}", command.group, command.name, command.payload)
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn clear_editor(
    edit_original: &mut Option<String>,
    edit_name: &mut String,
    edit_script: &mut String,
    edit_commands: &mut String,
) {
    edit_original.take();
    edit_name.clear();
    edit_script.clear();
    edit_commands.clear();
}

pub(crate) fn config_templates_dialog_ui(
    ui: &mut Ui<'_>,
    session: &mut Session,
    templates: &mut Vec<ConfigTemplate>,
    save_name: &mut String,
    commands: &mut Vec<QuickCommand>,
    editing: &mut bool,
    edit_original: &mut Option<String>,
    edit_name: &mut String,
    edit_script: &mut String,
    edit_commands: &mut String,
) {
    // 关闭后重置视图，下次打开回到列表页
    if !ui.is_dialog_open("config_templates") {
        *editing = false;
        return;
    }
    let mut persist = false;
    let mut apply_idx: Option<usize> = None;
    let mut edit_idx: Option<usize> = None;
    let mut remove_idx: Option<usize> = None;
    let mut save_editor = false;
    let mut clear_editor_requested = false;
    ui.dialog("config_templates")
        .title(tr("配置模板", "Config Templates"))
        .children(|ui| {
            if !*editing {
                // 列表视图
                ui.text(tr(
                    "保存当前会话的连接、显示、自定义解析、Modbus 与可视化等设置；应用模板时保留当前会话标题。",
                    "Save the current session's connection, display, custom parser, Modbus and visualization settings; applying a template keeps the current session title.",
                ))
                .text_sm()
                .muted();
                ui.row().w_fill().gap(8.0).items_center().children(|ui| {
                    ui.text_input(save_name)
                        .w_fill()
                        .placeholder(tr("模板名称", "Template name"));
                    if ui.button(tr("保存当前", "Save Current")).small().clicked() {
                        let trimmed = save_name.trim();
                        let template_name = if trimmed.is_empty() {
                            tr("未命名", "Untitled").to_string()
                        } else {
                            trimmed.to_string()
                        };
                        let state = session.to_state();
                        if let Some(existing) = templates.iter_mut().find(|t| t.name == template_name)
                        {
                            existing.state = state;
                            existing.commands = commands.clone();
                        } else {
                            templates.push(ConfigTemplate {
                                name: template_name,
                                state,
                                commands: commands.clone(),
                            });
                        }
                        save_name.clear();
                        persist = true;
                        session.toast = Some(tr("模板已保存", "Template saved").to_string());
                    }
                });
                ui.row().w_fill().gap(8.0).items_center().children(|ui| {
                    if ui
                        .button(tr("+ 新建模板", "+ New Template"))
                        .small()
                        .clicked()
                    {
                        clear_editor(edit_original, edit_name, edit_script, edit_commands);
                        *editing = true;
                    }
                    ui.spacer();
                    if ui.button(tr("关闭", "Close")).small().clicked() {
                        ui.close_dialog("config_templates");
                    }
                });
                ui.separator();
                if templates.is_empty() {
                    ui.text(tr("暂无模板", "No templates yet")).text_sm().muted();
                }
                let summaries: Vec<String> = templates.iter().map(template_summary).collect();
                for index in 0..templates.len() {
                    ui.row().w_fill().gap(6.0).items_center().children(|ui| {
                        ui.text(&templates[index].name)
                            .text_sm()
                            .w_fill()
                            .truncate();
                        ui.text(&summaries[index]).text_sm().muted().truncate();
                        if ui.button(tr("应用", "Apply")).small().clicked() {
                            apply_idx = Some(index);
                        }
                        if ui.button(tr("编辑", "Edit")).small().clicked() {
                            edit_idx = Some(index);
                        }
                        if ui.button(tr("删除", "Delete")).small().clicked() {
                            remove_idx = Some(index);
                        }
                    });
                }
            } else {
                // 编辑视图
                ui.text(if edit_original.is_some() {
                    tr("编辑模板", "Edit Template")
                } else {
                    tr("新建模板", "New Template")
                })
                .text_sm()
                .muted();
                ui.text(tr("名称", "Name")).text_sm().muted();
                ui.text_input(edit_name)
                    .w_fill()
                    .placeholder(tr("模板名称", "Template name"));
                ui.text(tr("Lua 脚本", "Lua Script")).text_sm().muted();
                ui.textarea(edit_script)
                    .mono()
                    .w_fill()
                    .multiline(6)
                    .placeholder(tr("-- Lua 脚本...", "-- Lua script..."));
                ui.text(tr("快捷命令", "Quick Commands")).text_sm().muted();
                ui.textarea(edit_commands)
                    .mono()
                    .w_fill()
                    .multiline(4)
                    .placeholder(tr(
                        "分组/名称=内容（分组可省略），每行一条",
                        "Group/Name=content (group optional), one per line",
                    ));
                ui.text(tr(
                    "快捷命令格式：分组/名称=内容（分组可省略），每行一条",
                    "Quick command format: Group/Name=content (group optional), one per line",
                ))
                .text_sm()
                .muted();
                ui.row().w_fill().gap(8.0).items_center().children(|ui| {
                    if ui
                        .button(tr("保存模板", "Save Template"))
                        .small()
                        .primary()
                        .clicked()
                    {
                        save_editor = true;
                    }
                    if ui.button(tr("清空", "Clear")).small().clicked() {
                        clear_editor_requested = true;
                    }
                    ui.spacer();
                    if ui.button(tr("取消", "Cancel")).small().clicked() {
                        clear_editor(edit_original, edit_name, edit_script, edit_commands);
                        *editing = false;
                    }
                });
            }
        });
    if save_editor {
        let template_name = edit_name.trim().to_string();
        if template_name.is_empty() {
            session.toast =
                Some(tr("模板名称不能为空", "Template name cannot be empty").to_string());
        } else {
            let parsed = parse_edit_commands(edit_commands);
            let position = edit_original
                .as_ref()
                .and_then(|original| templates.iter().position(|t| &t.name == original))
                .or_else(|| templates.iter().position(|t| t.name == template_name));
            if let Some(index) = position {
                let existing = &mut templates[index];
                existing.name = template_name;
                existing.state.script_source = edit_script.clone();
                existing.state.script_enabled = !edit_script.trim().is_empty();
                existing.commands = parsed;
            } else {
                let mut state = SessionState::default();
                state.script_source = edit_script.clone();
                state.script_enabled = !edit_script.trim().is_empty();
                templates.push(ConfigTemplate {
                    name: template_name,
                    state,
                    commands: parsed,
                });
            }
            clear_editor(edit_original, edit_name, edit_script, edit_commands);
            *editing = false;
            persist = true;
            session.toast = Some(tr("模板已保存", "Template saved").to_string());
        }
    }
    if clear_editor_requested {
        clear_editor(edit_original, edit_name, edit_script, edit_commands);
    }
    if let Some(index) = edit_idx {
        if let Some(template) = templates.get(index) {
            *edit_original = Some(template.name.clone());
            *edit_name = template.name.clone();
            *edit_script = template.state.script_source.clone();
            *edit_commands = format_edit_commands(&template.commands);
            *editing = true;
        }
    }
    if let Some(index) = apply_idx {
        if let Some(template) = templates.get(index) {
            let template_name = template.name.clone();
            let template_commands = template.commands.clone();
            session.apply_template(&template.state);
            *commands = template_commands;
            let _ = crate::storage::save_commands(commands);
            session.toast = Some(format!(
                "{} {template_name}",
                tr("已应用模板", "Applied template")
            ));
            ui.close_dialog("config_templates");
        }
    }
    if let Some(index) = remove_idx {
        if index < templates.len() {
            templates.remove(index);
            persist = true;
        }
    }
    if persist {
        let _ = save_config_templates(templates);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_edit_commands_supports_optional_group() {
        let commands = parse_edit_commands(
            "AT=AT\n调试/设备类型 = AT+GETDEVTYPE: \n/无分组= X \n=空名\n无等号\n",
        );
        assert_eq!(
            commands,
            vec![
                QuickCommand {
                    group: String::new(),
                    name: "AT".to_string(),
                    payload: "AT".to_string(),
                },
                QuickCommand {
                    group: "调试".to_string(),
                    name: "设备类型".to_string(),
                    payload: "AT+GETDEVTYPE:".to_string(),
                },
                QuickCommand {
                    group: String::new(),
                    name: "无分组".to_string(),
                    payload: "X".to_string(),
                },
            ]
        );
    }

    #[test]
    fn edit_commands_roundtrip() {
        let commands = vec![
            QuickCommand {
                group: "调试".to_string(),
                name: "版本".to_string(),
                payload: "AT+GMR".to_string(),
            },
            QuickCommand {
                group: String::new(),
                name: "AT".to_string(),
                payload: "AT".to_string(),
            },
        ];
        let text = format_edit_commands(&commands);
        assert_eq!(text, "调试/版本=AT+GMR\nAT=AT");
        assert_eq!(parse_edit_commands(&text), commands);
    }
}
