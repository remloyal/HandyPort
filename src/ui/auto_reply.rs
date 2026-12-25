use cpui::Ui;

use crate::i18n::tr;
use crate::session::{AutoReplyRule, Session};

pub(crate) fn auto_reply_dialog_ui(ui: &mut Ui<'_>, session: &mut Session) {
    let theme = ui.theme();
    let mut apply = false;
    ui.dialog("auto_reply")
        .title(tr("自动应答规则", "Auto Reply Rules"))
        .children(|ui| {
        ui.text(tr(
            "收到匹配内容时自动发送回复：关键字不区分大小写，re: 开头按正则匹配；文本回复追加当前行尾，HEX 回复按字节发送。",
            "Auto-send replies when received data matches: keywords are case-insensitive, prefix re: for regex; text replies append the current line ending, HEX replies are sent as bytes.",
        ))
        .text_sm()
        .muted();
        ui.checkbox(&mut session.auto_reply, tr("启用自动应答", "Enable Auto Reply"));
        ui.separator();
        let mut remove: Option<usize> = None;
        for index in 0..session.auto_reply_rules.len() {
            ui.column()
                .w_fill()
                .gap(4.0)
                .p(6.0)
                .bg_surface()
                .bordered()
                .rounded_sm()
                .children(|ui| {
                    ui.row().w_fill().gap(6.0).items_center().children(|ui| {
                        ui.checkbox(
                            &mut session.auto_reply_rules[index].enabled,
                            tr("启用", "Enabled"),
                        );
                        ui.text(tr("匹配", "Match")).text_sm().muted();
                        if ui
                            .text_input(&mut session.auto_reply_rules[index].pattern)
                            .mono()
                            .w_fill()
                            .placeholder(tr("关键字或 re:正则", "Keyword or re:regex"))
                            .changed()
                        {
                            apply = true;
                        }
                        if ui.button(tr("删除", "Delete")).small().clicked() {
                            remove = Some(index);
                        }
                    });
                    ui.row().w_fill().gap(6.0).items_center().children(|ui| {
                        ui.text(tr("回复", "Reply")).text_sm().muted();
                        ui.text_input(&mut session.auto_reply_rules[index].reply)
                            .mono()
                            .w_fill()
                            .placeholder(tr("文本或 HEX", "Text or HEX"));
                        ui.checkbox(&mut session.auto_reply_rules[index].hex, "HEX");
                        ui.text(tr("延迟", "Delay")).text_sm().muted();
                        ui.number_input(&mut session.auto_reply_rules[index].delay_ms, 0..=60_000)
                            .w(64)
                            .tooltip(tr(
                                "匹配后延迟多少毫秒发送",
                                "Delay in milliseconds before sending after a match",
                            ));
                        ui.text("ms").text_sm().muted();
                    });
                });
        }
        if let Some(index) = remove {
            session.auto_reply_rules.remove(index);
            apply = true;
        }
        if session.auto_reply_rules.is_empty() {
            ui.text(tr(
                "暂无规则，点击下方“添加规则”创建",
                "No rules yet. Click “Add Rule” below to create one",
            ))
            .text_sm()
            .muted();
        }
        if let Some(err) = &session.auto_reply_error {
            ui.text(err).text_sm().text_color(theme.danger);
        }
        ui.row().w_fill().gap(8.0).items_center().children(|ui| {
            if ui.button(tr("+ 添加规则", "+ Add Rule")).small().clicked() {
                session.auto_reply_rules.push(AutoReplyRule {
                    enabled: true,
                    pattern: String::new(),
                    reply: String::new(),
                    hex: false,
                    delay_ms: 0,
                });
                apply = true;
            }
            ui.spacer();
            if ui.button(tr("应用", "Apply")).small().clicked() {
                apply = true;
            }
            if ui.button(tr("关闭", "Close")).small().clicked() {
                ui.close_dialog("auto_reply");
            }
        });
    });
    if apply {
        session.apply_auto_reply_rules();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cpui::{App, Context, Offscreen, Theme};

    struct DialogApp {
        session: Session,
        opened: bool,
    }

    impl App for DialogApp {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            if !self.opened {
                ui.open_dialog("auto_reply");
                self.opened = true;
            }
            auto_reply_dialog_ui(ui, &mut self.session);
        }
    }

    fn write_bmp(path: &str, width: u32, height: u32, pixels: &[u32]) {
        let row_bytes = width * 4;
        let data_size = row_bytes * height;
        let mut out = Vec::with_capacity(54 + data_size as usize);
        out.extend_from_slice(b"BM");
        out.extend_from_slice(&(54 + data_size).to_le_bytes());
        out.extend_from_slice(&[0u8; 4]);
        out.extend_from_slice(&54u32.to_le_bytes());
        out.extend_from_slice(&40u32.to_le_bytes());
        out.extend_from_slice(&(width as i32).to_le_bytes());
        out.extend_from_slice(&(height as i32).to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&32u16.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&data_size.to_le_bytes());
        out.extend_from_slice(&[0u8; 16]);
        for y in (0..height).rev() {
            for x in 0..width {
                let px = pixels[(y * width + x) as usize];
                out.push((px & 0xff) as u8);
                out.push(((px >> 8) & 0xff) as u8);
                out.push(((px >> 16) & 0xff) as u8);
                out.push(0xff);
            }
        }
        std::fs::write(path, out).unwrap();
    }

    #[test]
    fn render_dialog_headless() {
        let mut session = Session::new(1, "测试".to_string());
        session.auto_reply_rules = vec![
            AutoReplyRule {
                enabled: true,
                pattern: "AT".to_string(),
                reply: "OK".to_string(),
                hex: false,
                delay_ms: 0,
            },
            AutoReplyRule {
                enabled: false,
                pattern: r"re:^TEMP:(\d+)$".to_string(),
                reply: "25 2E 35".to_string(),
                hex: true,
                delay_ms: 50,
            },
        ];
        let mut app = DialogApp { session, opened: false };
        let mut target = Offscreen::new(900.0, 600.0, 1.0).unwrap();
        let mut ctx = Context::new(Theme::light());
        for _ in 0..3 {
            ctx.frame(&mut target, &mut app);
        }
        let snap = target.snapshot();
        assert!(snap.pixels.iter().any(|&px| px & 0x00ff_ffff != 0x00ff_ffff));
        // 设置 HEADLESS_SNAPSHOT=1 时导出截图用于人工检查布局
        if std::env::var_os("HEADLESS_SNAPSHOT").is_some() {
            write_bmp("target/headless_dialog.bmp", snap.width, snap.height, &snap.pixels);
        }
    }
}
