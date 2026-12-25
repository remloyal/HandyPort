    use super::*;
    use super::auto_reply::auto_reply_matches;
    use chrono::Utc;
    use encoding_rs::GBK;

    #[test]
    fn hex_parsing_tolerates_separators_and_prefix() {
        assert_eq!(parse_hex("48 65 6c 6C 6F").unwrap(), b"Hello");
        assert_eq!(parse_hex("0x01,0x02;ff").unwrap(), vec![1, 2, 0xFF]);
        assert_eq!(parse_hex("48656C6C6F").unwrap(), b"Hello");
        assert!(parse_hex("4G").unwrap_err().contains("不是十六进制"));
        assert!(parse_hex("486").unwrap_err().contains("奇数"));
    }

    #[test]
    fn hex_formatting_splits_lines() {
        let bytes: Vec<u8> = (0..18).collect();
        let text = format_hex(&bytes);
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].split(' ').count(), 16);
        assert_eq!(lines[1], "10 11");
        assert_eq!(format_hex_inline(&[1, 2, 255]), "01 02 FF");
    }

    #[test]
    fn decoding_normalizes_and_masks_controls() {
        assert_eq!(decode_text(b"a\r\nb\x01c\r", EncodingKind::Utf8), "a\nb·c");
        let gbk = GBK.encode("中文").0.into_owned();
        assert_eq!(decode_text(&gbk, EncodingKind::Gbk), "中文");
    }

    #[test]
    fn session_log_trim_and_rows() {
        let mut session = Session::new(1, "测试".to_string());
        for i in 0..MAX_ENTRIES + 10 {
            session.push_entry(EntryKind::Rx, vec![i as u8], None);
        }
        assert_eq!(session.entries.len(), MAX_ENTRIES);
        assert_eq!(session.rows.len(), MAX_ENTRIES);
        session.push_entry(EntryKind::Tx, vec![1], None);
        session.show_tx = false;
        session.rebuild_rows();
        assert_eq!(session.rows.len(), session.entries.len() - 1);
    }

    #[test]
    fn trims_hid_padding_rules() {
        assert_eq!(trim_hid_padding(b"abc\0\0tail"), b"abc");
        assert_eq!(trim_hid_padding(b"abc\xff\xff"), b"abc");
        assert_eq!(trim_hid_padding(b"\0\x0a"), b"");
        assert_eq!(trim_hid_padding(b"abc"), b"abc");
    }

    #[test]
    fn hid_rx_annotates_report_id_and_trims_ascii_padding() {
        let mut session = Session::new(1, "测试".to_string());
        session.kind = Kind::Hid;
        session.hid_info = Some(HidReportInfo {
            numbered: true,
            ..Default::default()
        });
        session.push_entry(EntryKind::Rx, b"OK\0\0".to_vec(), Some(1));
        let row = session.rows.back().unwrap();
        assert!(row.text.contains("RX(1)  OK"));
        assert!(!row.text.contains('·'));

        // HEX 显示保留原始字节（报告 ID 已剥离）
        session.display_mode = DisplayMode::Hex;
        session.rebuild_rows();
        assert!(session.rows.back().unwrap().text.contains("RX(1)  4F 4B 00 00"));

        // HEX + ASCII 同屏
        session.display_mode = DisplayMode::Both;
        session.rebuild_rows();
        let text = &session.rows.back().unwrap().text;
        assert!(text.contains("0000  4F 4B"));
        assert!(text.contains("|OK|"));

        // 关闭裁剪后 ASCII 把 0x00 映射为 ·
        session.display_mode = DisplayMode::Ascii;
        session.hid.trim_padding = false;
        session.rebuild_rows();
        assert!(session.rows.back().unwrap().text.contains("RX(1)  OK··"));
    }

    #[test]
    fn delta_and_keyword_highlight() {
        assert!(format_hex_ascii(b"Hello").starts_with("0000  48 65 6C 6C 6F"));
        assert!(format_hex_ascii(b"Hello").ends_with("|Hello|"));
        assert!(format_hex_ascii(&[b'A'; 17]).contains("\n0010  41"));

        let mut session = Session::new(1, "测试".to_string());
        session.show_delta = true;
        session.log_keywords = "volt, warn".to_string();
        session.push_entry(EntryKind::Rx, b"voltage 3.3".to_vec(), None);
        assert!(session.rows[0].highlight);
        session.push_entry(EntryKind::Rx, b"current 0.5".to_vec(), None);
        // 第二条才有与上一条的时间差
        assert!(session.rows.back().unwrap().text.contains("ms]"));
        assert!(!session.rows.back().unwrap().highlight);
    }

    #[test]
    fn payload_uses_hex_and_line_ending() {
        let mut session = Session::new(1, "测试".to_string());
        session.send_text = "41 42".to_string();
        session.send_hex = true;
        session.line_ending = LineEnding::CrLf;
        assert_eq!(session.build_payload().unwrap(), b"AB\r\n");
        session.send_text = "AT".to_string();
        session.send_hex = false;
        session.line_ending = LineEnding::Lf;
        assert_eq!(session.build_payload().unwrap(), b"AT\n");
        session.send_text = "zz".to_string();
        session.send_hex = true;
        assert!(session.build_payload().is_err());
    }

    #[test]
    fn wave_rules_extract_and_backfill_from_log() {
        let mut session = Session::new(1, "测试".to_string());
        session.viz = VizMode::Curve;
        session.push_entry(EntryKind::Rx, b"V=3.30V temp 25.5\r\n".to_vec(), None);
        session.apply_wave_rule(); // 默认：所有数值
        let values: Vec<f32> = session.wave.samples().iter().copied().collect();
        assert_eq!(values.len(), 2);
        assert!((values[0] - 3.3).abs() < 1e-6);
        assert!((values[1] - 25.5).abs() < 1e-6);

        session.set_wave_preset(1); // 电压 V 后缀
        assert_eq!(session.wave.len(), 1);
        assert!((session.wave.last().unwrap() - 3.3).abs() < 1e-6);

        let mut session = Session::new(1, "测试".to_string());
        session.viz = VizMode::Curve;
        session.push_entry(
            EntryKind::Rx,
            "电压: 3.7\r\nVoltage=5.0V".as_bytes().to_vec(),
            None,
        );
        session.set_wave_preset(2); // 电压关键字
        assert_eq!(session.wave.len(), 2);

        session.wave_preset = 3;
        session.wave_pattern = "(".to_string();
        session.apply_wave_rule();
        assert!(session.wave_rule_error.is_some());
        assert_eq!(session.wave.len(), 0);
    }

    #[test]
    fn curve_zoom_anchors_cursor_and_clamps() {
        // 以 50% 处为锚点放大 2 倍：数据位置保持 0.5
        let (zoom, pan) = curve_zoom_view(1.0, 0.0, 0.5, 2.0);
        assert!((zoom - 2.0).abs() < 1e-6);
        assert!((pan - 0.25).abs() < 1e-6);
        assert!((pan + 0.5 * (1.0 / zoom) - 0.5).abs() < 1e-6);

        // 继续放大：zoom 限制在 50，pan 不越界
        let (zoom, pan) = curve_zoom_view(zoom, pan, 1.0, 100.0);
        assert_eq!(zoom, 50.0);
        assert!(pan >= 0.0 && pan <= 1.0 - 1.0 / 50.0 + 1e-6);

        // 缩回最小 1 倍并归位
        let (zoom, pan) = curve_zoom_view(50.0, 0.98, 0.0, 0.001);
        assert_eq!(zoom, 1.0);
        assert_eq!(pan, 0.0);

        // 光标比例越界按边界处理
        let (zoom, pan) = curve_zoom_view(1.0, 0.0, 2.0, 2.0);
        assert_eq!(zoom, 2.0);
        assert!((pan - 0.5).abs() < 1e-6);
    }

    #[test]
    fn curve_pan_respects_bounds() {
        // 2 倍视图 span=0.5
        assert!((curve_pan_by(2.0, 0.25, 0.5) - 0.0).abs() < 1e-6);
        assert!((curve_pan_by(2.0, 0.25, -0.5) - 0.5).abs() < 1e-6);
        assert_eq!(curve_pan_by(2.0, 0.0, 1.0), 0.0);
        assert_eq!(curve_pan_by(2.0, 0.5, -1.0), 0.5);
        // 未缩放时无法平移
        assert_eq!(curve_pan_by(1.0, 0.0, 0.3), 0.0);
        // 非法缩放值按范围处理
        assert_eq!(curve_pan_by(1000.0, 0.0, 1.0), 0.0);
    }

    #[test]
    fn custom_separator_escapes_and_keywords() {
        assert_eq!(decode_separator("\\r\\n", EncodingKind::Utf8), b"\r\n");
        assert_eq!(
            decode_separator("\\x00\\x0A", EncodingKind::Utf8),
            vec![0x00, 0x0A]
        );
        assert_eq!(decode_separator("，", EncodingKind::Utf8), "，".as_bytes());
        assert_eq!(
            parse_keywords("电压, 电流；temp"),
            vec!["电压", "电流", "temp"]
        );
    }

    #[test]
    fn custom_protocol_splits_frames_parses_fields_and_waveform() {
        let mut session = Session::new(1, "测试".to_string());
        session.protocol = Protocol::Custom;
        session.viz = VizMode::Curve;
        session.custom.rules = vec![
            CustomRule {
                name: "电压".to_string(),
                pattern: r"电压\s*[:：=]\s*(-?\d+(?:\.\d+)?)".to_string(),
            },
            CustomRule {
                name: "电流".to_string(),
                pattern: r"电流\s*[:：=]\s*(-?\d+(?:\.\d+)?)".to_string(),
            },
        ];
        session.custom.plot_field = "电压".to_string();
        session.apply_custom_rules();

        // 跨两次接收才构成完整帧
        session.on_rx("电压: 3.3V 电".as_bytes().to_vec(), None);
        assert_eq!(session.rows.len(), 0);
        session.on_rx(
            "流: 0.5A\n电压: 3.4V 电流: 0.6A\n".as_bytes().to_vec(),
            None,
        );
        assert_eq!(session.rows.len(), 4); // 两帧 RX + 两条解析 Note
        assert!(session.rows[0].text.contains("电压: 3.3V"));
        assert!(session.rows[1].text.contains("电压=3.3"));
        assert!(session.rows[1].text.contains("电流=0.5"));
        assert_eq!(session.custom_last_fields.len(), 2);
        assert!(session
            .custom_last_fields
            .iter()
            .any(|(name, value)| name == "电压" && value == "3.4"));
        assert_eq!(session.wave.len(), 2);
        assert!((session.wave.last().unwrap() - 3.4).abs() < 1e-6);

        // 关键字过滤 + 高亮
        session.clear_log();
        session.wave.clear();
        session.custom.keywords = "告警".to_string();
        session.on_rx("电压: 1.0V\n告警: 过压\n".as_bytes().to_vec(), None);
        assert_eq!(session.rows.len(), 1);
        assert!(session.rows[0].highlight);
    }

    #[test]
    fn custom_fixed_length_splits_across_chunks() {
        let mut session = Session::new(1, "测试".to_string());
        session.protocol = Protocol::Custom;
        session.custom.frame_mode = FrameMode::FixedLength;
        session.custom.fixed_length = 4;
        session.on_rx(b"AB".to_vec(), None);
        assert_eq!(session.rows.len(), 0);
        // 剩余 2 字节再拼出两帧
        session.on_rx(b"CDEFGH".to_vec(), None);
        assert_eq!(session.rows.len(), 2);
        assert!(session.rows[0].text.contains("ABCD"));
        assert!(session.rows[1].text.contains("EFGH"));
        // 不足一帧的尾部保留到下次接收
        session.on_rx(b"XY".to_vec(), None);
        assert_eq!(session.rows.len(), 2);
        session.on_rx(b"ZW".to_vec(), None);
        assert_eq!(session.rows.len(), 3);
        assert!(session.rows[2].text.contains("XYZW"));
    }

    #[test]
    fn custom_header_footer_drops_garbage_and_handles_split_chunks() {
        let mut session = Session::new(1, "测试".to_string());
        session.protocol = Protocol::Custom;
        session.custom.frame_mode = FrameMode::HeaderFooter;
        session.custom.header = "AA 55".to_string();
        session.custom.footer = "0D 0A".to_string();

        // 垃圾数据 + 被截断的帧头
        session.on_rx(b"junk\xAA".to_vec(), None);
        session.on_rx(b"UOKA\r".to_vec(), None);
        assert_eq!(session.rows.len(), 0);
        // 补齐第一帧并紧跟第二帧，末尾再留半个帧头
        session
            .on_rx(b"\n\xAA\x55OKB\r\n\xAA".to_vec(), None);
        assert_eq!(session.rows.len(), 2);
        assert!(session.rows[0].text.contains("OKA"));
        assert!(session.rows[1].text.contains("OKB"));
        // 剩余半个帧头在下次补齐后可继续拆帧
        session
            .on_rx(b"\x55OKC\r\n".to_vec(), None);
        assert_eq!(session.rows.len(), 3);
        assert!(session.rows[2].text.contains("OKC"));
    }

    #[test]
    fn custom_length_field_le_be_adjust_and_resync() {
        // 小端 + 正调整：长度字段为负载长度 3，adjust=4 得到总帧长 7
        let mut session = Session::new(1, "测试".to_string());
        session.protocol = Protocol::Custom;
        session.custom.frame_mode = FrameMode::LengthField;
        session.custom.header = "AA 55".to_string();
        session.custom.length_offset = 2;
        session.custom.length_size = 2;
        session.custom.length_big_endian = false;
        session.custom.length_adjust = 4;
        session.on_rx(b"junk\xAA\x55\x03\x00OKA".to_vec(), None);
        assert_eq!(session.rows.len(), 1);
        assert!(session.rows[0].text.contains("OKA"));

        // 大端 + 负调整：长度字段值 8，adjust=-2 得到总帧长 6
        let mut session = Session::new(1, "测试".to_string());
        session.protocol = Protocol::Custom;
        session.custom.frame_mode = FrameMode::LengthField;
        session.custom.length_size = 2;
        session.custom.length_big_endian = true;
        session.custom.length_adjust = -2;
        session.on_rx(b"\x00\x08HI".to_vec(), None);
        assert_eq!(session.rows.len(), 0);
        session.on_rx(b"!?".to_vec(), None);
        assert_eq!(session.rows.len(), 1);
        assert!(session.rows[0].text.contains("HI!?"));

        // 头一帧长度非法（0），丢弃字节后重新对齐帧头并解析后续完整帧
        let mut session = Session::new(1, "测试".to_string());
        session.protocol = Protocol::Custom;
        session.custom.frame_mode = FrameMode::LengthField;
        session.custom.header = "AA 55".to_string();
        session.custom.length_offset = 2;
        session.custom.length_size = 2;
        session.custom.length_adjust = 0;
        session
            .on_rx(b"\xAA\x55\x00\x00\xAA\x55\x06\x00OK".to_vec(), None);
        assert_eq!(session.rows.len(), 1);
        assert!(session.rows[0].text.contains("OK"));

        // 总帧长正好等于帧头 + 长度字段（无额外负载）也应被接受
        let mut session = Session::new(1, "测试".to_string());
        session.protocol = Protocol::Custom;
        session.custom.frame_mode = FrameMode::LengthField;
        session.custom.header = "AA 55".to_string();
        session.custom.length_offset = 2;
        session.custom.length_size = 2;
        session.on_rx(b"\xAA\x55\x05\x00A".to_vec(), None);
        assert_eq!(session.rows.len(), 1);
    }

    #[test]
    fn custom_framing_extracts_payload_only_and_validates_config() {
        let mut session = Session::new(1, "测试".to_string());
        session.protocol = Protocol::Custom;
        session.custom.frame_mode = FrameMode::LengthField;
        session.custom.header = "AA 55".to_string();
        session.custom.length_offset = 2;
        session.custom.length_size = 2;
        // 总帧长 5：AA 55 + 长度字段 05 00 + 负载 "7"，字段解析不应取到帧头/长度里的数字
        session.on_rx(b"\xAA\x55\x05\x007".to_vec(), None);
        assert_eq!(
            session.custom_last_fields,
            vec![("数值".to_string(), "7".to_string())]
        );

        session.custom.frame_mode = FrameMode::HeaderFooter;
        session.custom.header = "AA 55".to_string();
        session.custom.footer = "0D 0A".to_string();
        session.on_rx(b"\xAA\x55T=12\x0D\x0A".to_vec(), None);
        assert_eq!(
            session.custom_last_fields,
            vec![("数值".to_string(), "12".to_string())]
        );

        session.custom.header = "ZZ".to_string();
        assert!(custom_frame_config_error(&session.custom).is_some());
        session.custom.header = String::new();
        session.custom.footer = String::new();
        assert!(custom_frame_config_error(&session.custom).is_some());
        session.custom.footer = "0D 0A".to_string();
        assert!(custom_frame_config_error(&session.custom).is_none());
    }

    #[test]
    fn custom_config_old_json_uses_frame_defaults() {
        let cfg: CustomConfig = serde_json::from_str(
            r#"{"frame_sep":"\\n","keywords":"","plot_field":"","rules":[]}"#,
        )
        .unwrap();
        assert_eq!(cfg.frame_mode, FrameMode::Separator);
        assert_eq!(cfg.length_size, 2);
        assert_eq!(cfg.length_offset, 0);
        assert_eq!(cfg.length_adjust, 0);
        assert_eq!(cfg.fixed_length, 8);
        assert!(!cfg.checksum_enabled);
        assert_eq!(cfg.checksum_kind, ChecksumKind::Crc16);
        assert!(!cfg.checksum_big_endian);
        assert!(cfg.checksum_drop);
        assert!(cfg.header.is_empty() && cfg.footer.is_empty());
    }

    #[test]
    fn custom_checksum_validates_and_handles_mismatch() {
        fn make_frame(data: &[u8], kind: ChecksumKind, big_endian: bool) -> Vec<u8> {
            let mut frame = data.to_vec();
            match kind {
                ChecksumKind::Crc16 => {
                    let crc = crate::modbus::crc16(data);
                    if big_endian {
                        frame.extend_from_slice(&crc.to_be_bytes());
                    } else {
                        frame.extend_from_slice(&crc.to_le_bytes());
                    }
                }
                ChecksumKind::Crc32 => {
                    let crc = crc32(data);
                    if big_endian {
                        frame.extend_from_slice(&crc.to_be_bytes());
                    } else {
                        frame.extend_from_slice(&crc.to_le_bytes());
                    }
                }
                ChecksumKind::Sum8 => {
                    frame.push(data.iter().fold(0u8, |acc, b| acc.wrapping_add(*b)));
                }
            }
            frame
        }

        let cases = [
            (ChecksumKind::Crc16, false),
            (ChecksumKind::Crc16, true),
            (ChecksumKind::Crc32, false),
            (ChecksumKind::Crc32, true),
            (ChecksumKind::Sum8, false),
        ];
        for (kind, big_endian) in cases {
            let mut session = Session::new(1, "测试".to_string());
            session.protocol = Protocol::Custom;
            session.custom.frame_mode = FrameMode::FixedLength;
            session.custom.checksum_enabled = true;
            session.custom.checksum_kind = kind;
            session.custom.checksum_big_endian = big_endian;
            session.custom.checksum_drop = true;
            session.custom.rules = vec![CustomRule {
                name: "值".to_string(),
                pattern: r"V=(-?\d+)".to_string(),
            }];
            session.apply_custom_rules();

            let good = make_frame(b"V=12", kind, big_endian);
            session.custom.fixed_length = good.len() as u32;
            session.on_rx(good, None);
            assert_eq!(
                session.rows[0].kind,
                EntryKind::Rx,
                "kind={kind:?} be={big_endian}"
            );
            assert!(!session.rows.iter().any(|row| row.kind == EntryKind::Error));
            assert!(session.rows.iter().any(|row| row.text.contains("值=12")));
            assert_eq!(
                session.custom_last_fields,
                vec![("值".to_string(), "12".to_string())]
            );

            // 篡改最后一个字节：校验失败，丢弃帧并记录错误提示
            let mut bad = make_frame(b"V=12", kind, big_endian);
            *bad.last_mut().unwrap() ^= 0xFF;
            session.clear_log();
            session.custom_last_fields.clear();
            session.on_rx(bad, None);
            assert_eq!(session.rows.len(), 1, "kind={kind:?} be={big_endian}");
            assert_eq!(session.rows[0].kind, EntryKind::Error);
            assert!(session.rows[0].text.contains("自定义帧校验失败: 期望"));
            assert!(session.rows[0].text.contains("实际"));
            assert!(session.custom_last_fields.is_empty());
        }

        // 不丢弃时保留 RX 行并高亮，仍解析字段
        let mut session = Session::new(1, "测试".to_string());
        session.protocol = Protocol::Custom;
        session.custom.frame_mode = FrameMode::FixedLength;
        session.custom.checksum_enabled = true;
        session.custom.checksum_kind = ChecksumKind::Crc16;
        session.custom.checksum_drop = false;
        session.custom.rules = vec![CustomRule {
            name: "值".to_string(),
            pattern: r"V=(-?\d+)".to_string(),
        }];
        session.apply_custom_rules();
        let mut bad = make_frame(b"V=12", ChecksumKind::Crc16, false);
        *bad.last_mut().unwrap() ^= 0xFF;
        session.custom.fixed_length = bad.len() as u32;
        session.on_rx(bad, None);
        assert_eq!(session.rows.len(), 3);
        assert_eq!(session.rows[0].kind, EntryKind::Error);
        assert_eq!(session.rows[1].kind, EntryKind::Rx);
        assert!(session.rows[1].highlight);
        assert!(session.rows[2].text.contains("值=12"));
        assert_eq!(
            session.custom_last_fields,
            vec![("值".to_string(), "12".to_string())]
        );

        // 帧长不足校验字节 + 1 时也视为失败
        session.clear_log();
        session.custom.checksum_drop = true;
        session.custom.fixed_length = 1;
        session.on_rx(b"V".to_vec(), None);
        assert_eq!(session.rows.len(), 1);
        assert_eq!(session.rows[0].kind, EntryKind::Error);
    }

    #[test]
    fn custom_invalid_rule_reports_error() {
        let mut session = Session::new(1, "测试".to_string());
        session.custom.rules = vec![CustomRule {
            name: "电压".to_string(),
            pattern: "(".to_string(),
        }];
        session.apply_custom_rules();
        assert!(session.custom_rules_error.is_some());
    }

    #[test]
    fn custom_rebuild_backfills_fields_and_wave() {
        let mut session = Session::new(1, "测试".to_string());
        session.protocol = Protocol::Custom;
        session.push_entry(EntryKind::Rx, "电压: 1.5V".as_bytes().to_vec(), None);
        session.viz = VizMode::Values;
        session.wave_pattern = "(".to_string(); // 非原始协议下波形正则错误不应影响自定义解析回填
        session.apply_wave_rule();
        assert!(session.wave_rule_error.is_none());
        assert_eq!(session.wave.len(), 1);
        assert!((session.wave.last().unwrap() - 1.5).abs() < 1e-6);
        assert!(session
            .custom_last_fields
            .iter()
            .any(|(name, value)| name == "数值" && value == "1.5"));
    }

    #[test]
    fn send_text_tools_convert() {
        let mut session = Session::new(1, "测试".to_string());
        session.send_text = "41 42".to_string();
        session.send_hex = true;
        session.toggle_hex_text();
        assert!(!session.send_hex);
        assert_eq!(session.send_text, "AB");
        session.toggle_hex_text();
        assert!(session.send_hex);
        assert_eq!(session.send_text, "41 42");

        session.send_text = "{\"a\":1}".to_string();
        session.format_json();
        assert!(session.send_text.contains('\n'));
        session.merge_lines();
        assert_eq!(session.send_text, "{ \"a\": 1 }");

        session.send_text = "ts=1700000000".to_string();
        session.toggle_timestamp();
        assert!(session.send_text.contains("2023-11-1"));
        session.toggle_timestamp();
        assert!(session.send_text.contains("1700000000"));
    }

    #[test]
    fn timestamp_formatting_and_validation() {
        let dt = Local
            .with_ymd_and_hms(2026, 12, 24, 21, 30, 5)
            .single()
            .unwrap();
        let ms = dt.timestamp_millis();
        assert_eq!(
            format_timestamp(ms, "%Y-%m-%d %H:%M:%S%.3f"),
            "2026-12-24 21:30:05.000"
        );
        assert_eq!(format_timestamp(ms, "%H:%M:%S"), "21:30:05");
        // ...Z 结尾按 UTC 输出
        let utc_ms = Utc
            .with_ymd_and_hms(2026, 12, 24, 13, 30, 5)
            .single()
            .unwrap()
            .timestamp_millis();
        assert_eq!(
            format_timestamp(utc_ms, "%Y-%m-%dT%H:%M:%SZ"),
            "2026-12-24T13:30:05Z"
        );
        assert!(is_valid_time_format("%Y-%m-%d %H:%M:%S%.3f"));
        assert!(!is_valid_time_format("%Q"));
        assert!(!is_valid_time_format("  "));
        // 非法格式回退默认格式
        assert_eq!(format_timestamp(ms, "%Q"), "2026-12-24 21:30:05.000");

        let mut session = Session::new(1, "测试".to_string());
        session.push_entry(EntryKind::Rx, b"x".to_vec(), None);
        session.time_format = "%H:%M:%S".to_string();
        session.rebuild_rows();
        let text = &session.rows.back().unwrap().text;
        assert_eq!(text.matches(':').count(), 2);
    }

    #[test]
    fn checksum_and_csv_tools() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
        assert_eq!(crc32(b""), 0);
        let mut session = Session::new(1, "测试".to_string());
        session.send_text = "01 03".to_string();
        session.send_hex = true;
        session.append_checksum(ChecksumKind::Crc16);
        let expected = crate::modbus::crc16(&[1, 3]).to_le_bytes();
        assert!(session.send_text.ends_with(&format_hex_inline(&expected)));

        session.channels.push(WaveChannel {
            name: "电压".to_string(),
            samples: VecDeque::from(vec![1.5f32, 2.0]),
        });
        session.channels.push(WaveChannel {
            name: "电流".to_string(),
            samples: VecDeque::from(vec![0.5f32]),
        });
        let csv = session.export_csv_text();
        assert!(csv.contains("sample,电压,电流"));
        assert!(csv.contains("0,1.5,0.5"));
        assert!(csv.contains("1,2,"));
    }

    #[test]
    fn csv_escape_handles_special_chars() {
        assert_eq!(csv_escape("plain text"), "plain text");
        assert_eq!(csv_escape("a,b"), "\"a,b\"");
        assert_eq!(csv_escape("say \"hi\""), "\"say \"\"hi\"\"\"");
        assert_eq!(csv_escape("a\nb"), "\"a\nb\"");
        assert_eq!(csv_escape("a\r\nb"), "\"a\r\nb\"");
    }

    #[test]
    fn exports_log_csv_with_bom_and_escaped_rows() {
        let mut session = Session::new(1, "测试".to_string());
        session.show_time = false;
        session.push_entry(EntryKind::Rx, b"a,b".to_vec(), None);
        session.push_entry(EntryKind::Tx, b"hi".to_vec(), None);
        session.push_note("提示, \"quoted\"", EntryKind::Note);
        session.push_note("出错了", EntryKind::Error);
        let csv = session.export_log_csv();
        assert!(csv.starts_with('\u{feff}'));
        let lines: Vec<&str> = csv.trim_end_matches("\r\n").split("\r\n").collect();
        assert_eq!(lines[0], "\u{feff}序号,类型,内容");
        assert_eq!(lines.len(), 5);
        assert_eq!(lines[1], "1,RX,\"RX  a,b\"");
        assert_eq!(lines[2], "2,TX,TX  hi");
        assert_eq!(lines[3], "3,提示,\"提示  提示, \"\"quoted\"\"\"");
        assert_eq!(lines[4], "4,错误,错误  出错了");
    }

    #[test]
    fn exports_log_range_text_and_csv() {
        let mut session = Session::new(1, "测试".to_string());
        session.show_time = false;
        session.push_entry(EntryKind::Rx, b"one".to_vec(), None);
        session.push_entry(EntryKind::Tx, b"two".to_vec(), None);
        session.push_note("三", EntryKind::Note);
        for (entry, time_ms) in session.entries.iter_mut().zip([1_000i64, 2_000, 3_000]) {
            entry.time_ms = time_ms;
        }
        assert_eq!(
            session.export_log_range_text(None, None),
            "RX  one\r\nTX  two\r\n提示  三\r\n"
        );
        assert_eq!(
            session.export_log_range_text(Some(2_000), Some(2_000)),
            "TX  two\r\n"
        );
        assert_eq!(
            session.export_log_range_text(Some(2_000), None),
            "TX  two\r\n提示  三\r\n"
        );
        assert_eq!(session.export_log_range_text(None, Some(1_000)), "RX  one\r\n");
        assert_eq!(session.export_log_range_text(Some(5_000), None), "");

        let csv = session.export_log_range_csv(Some(2_000), Some(3_000));
        let lines: Vec<&str> = csv.trim_end_matches("\r\n").split("\r\n").collect();
        assert_eq!(lines[0], "\u{feff}序号,类型,内容");
        assert_eq!(lines.len(), 3);
        assert_eq!(lines[1], "1,TX,TX  two");
        assert_eq!(lines[2], "2,提示,提示  三");
        let empty = session.export_log_range_csv(Some(5_000), None);
        assert_eq!(empty, "\u{feff}序号,类型,内容\r\n");
    }

    #[test]
    fn exports_spectrum_csv_header_and_bins() {
        let mut session = Session::new(1, "测试".to_string());
        session.sample_rate_hz = 800;
        for _ in 0..8 {
            session.wave.push(1.0);
        }
        let csv = session.export_spectrum_csv();
        assert!(csv.starts_with('\u{feff}'));
        let lines: Vec<&str> = csv.trim_end_matches("\r\n").split("\r\n").collect();
        assert_eq!(lines[0], "\u{feff}频率(Hz),幅度");
        let samples: Vec<f32> = session.wave.samples().iter().copied().collect();
        let (bins, n) =
            crate::spectrum::magnitude_spectrum_window(&samples, 512, session.spectrum_window);
        assert_eq!(bins.len(), 4);
        assert_eq!(n, 8);
        assert_eq!(lines.len(), bins.len() + 1);
        for (bin, &magnitude) in bins.iter().enumerate() {
            let hz = bin as f32 * session.sample_rate_hz as f32 / n as f32;
            assert_eq!(
                lines[bin + 1],
                format!("{},{}", csv_number(hz), csv_number(magnitude))
            );
        }
        assert!(lines[2].starts_with("100,"));
    }

    #[test]
    fn log_search_filter_and_state_roundtrip() {
        let mut session = Session::new(1, "测试".to_string());
        session.push_entry(EntryKind::Rx, b"voltage 3.3".to_vec(), None);
        session.push_entry(EntryKind::Rx, b"current 0.5".to_vec(), None);
        session.log_search = "VOLT".to_string();
        session.filter_log = true;
        session.rebuild_rows();
        assert_eq!(session.rows.len(), 1);
        assert!(session.rows[0].text.contains("voltage"));
        session.filter_log = false;
        session.rebuild_rows();
        assert_eq!(session.rows.len(), 2);

        session.custom.rules.push(CustomRule {
            name: "电流".to_string(),
            pattern: "电流\\s*[:：=]\\s*(\\d+)".to_string(),
        });
        session.batch_delay_ms = 80;
        session.auto_save = true;
        let state = session.to_state();
        let mut restored = Session::new(2, "new".to_string());
        restored.apply_state(&state);
        assert_eq!(restored.title, "测试");
        assert_eq!(restored.custom.rules.len(), 2);
        assert_eq!(restored.batch_delay_ms, 80);
        assert!(restored.auto_save);
        assert_eq!(restored.rows.len(), 0);
    }

    #[test]
    fn imports_saved_log_text() {
        let mut session = Session::new(1, "测试".to_string());
        let log = "[2026-01-01 00:00:00.000] RX  AT+GETSN:\r\n[2026-01-01 00:00:00.100] TX(1)  41 42\r\n[2026-01-01 00:00:00.200] 提示  已打开\r\n";
        let (total, rx) = session.import_log_text(log);
        assert_eq!(total, 2);
        assert_eq!(rx, 1);
        assert_eq!(session.rows.len(), 2);
        assert!(session.rows[0].text.contains("RX  AT+GETSN:"));
        assert!(session.rows[1].text.contains("TX(1)  AB"));
        assert_eq!(session.rx_bytes, 9);
    }

    #[test]
    fn saves_image_bmp() {
        let mut session = Session::new(1, "测试".to_string());
        session.image = ImageConfig {
            width: 1,
            height: 2,
            format: ImageFormat::Rgb888,
        };
        session.image_frame = vec![255, 0, 0, 0, 255, 0];
        let path = std::env::temp_dir().join("serial_assistant_test.bmp");
        session.save_image_bmp(&path).unwrap();
        let data = std::fs::read(&path).unwrap();
        assert_eq!(&data[..2], b"BM");
        assert_eq!(data.len(), 54 + 2 * 4);
        // 自下而上：第一行像素是第二行绿色 (BGR: 0,255,0)
        assert_eq!(&data[54..57], &[0, 255, 0]);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn saves_image_png() {
        let mut session = Session::new(1, "测试".to_string());
        session.image = ImageConfig {
            width: 2,
            height: 2,
            format: ImageFormat::Rgb888,
        };
        session.image_frame = vec![255, 0, 0, 0, 255, 0, 0, 0, 255, 255, 255, 0];
        let path = std::env::temp_dir().join(format!(
            "serial_assistant_png_test_{}.png",
            std::process::id()
        ));
        session.save_image_png(&path).unwrap();
        assert!(path.exists());
        let img = image::open(&path).unwrap();
        assert_eq!((img.width(), img.height()), (2, 2));
        assert_eq!(img.to_rgb8().get_pixel(0, 0).0, [255, 0, 0]);
        let _ = std::fs::remove_file(&path);

        // 没有完整帧时返回错误
        let empty = Session::new(2, "空".to_string());
        assert!(empty.save_image_png(&path).is_err());
        assert!(empty.save_image_original(&path).is_err());
    }

    #[test]
    fn image_frames_and_original_tracking() {
        // 原始帧：每收到一个完整帧计数加一，clear 后归零并重置视图
        let mut session = Session::new(1, "测试".to_string());
        session.image = ImageConfig {
            width: 2,
            height: 2,
            format: ImageFormat::Gray8,
        };
        session.image_feed(&[1, 2, 3, 4]);
        assert_eq!(session.image_frames, 1);
        session.image_feed(&[5, 6, 7, 8, 9, 10, 11, 12]);
        assert_eq!(session.image_frames, 3);
        session.image_zoom = 2.0;
        session.image_pan = (5.0, -5.0);
        session.image_drag = Some((1.0, 1.0));
        session.clear_image();
        assert_eq!(session.image_frames, 0);
        assert!(session.image_original.is_none());
        assert_eq!(session.image_zoom, 1.0);
        assert_eq!(session.image_pan, (0.0, 0.0));
        assert!(session.image_drag.is_none());

        // 压缩帧：成功解码时记录原始压缩字节并计数
        let rgb = image::RgbImage::from_pixel(4, 4, image::Rgb([10, 20, 30]));
        let mut png = Vec::new();
        image::DynamicImage::ImageRgb8(rgb)
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        let mut session = Session::new(2, "压缩".to_string());
        session.image.format = ImageFormat::Compressed;
        session.image_feed(&png);
        assert_eq!(session.image_frames, 1);
        assert_eq!(session.image_original.as_deref(), Some(png.as_slice()));
        session.image_feed(&png);
        assert_eq!(session.image_frames, 2);
        let path = std::env::temp_dir().join(format!(
            "serial_assistant_original_test_{}",
            std::process::id()
        ));
        session.save_image_original(&path).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), png);
        let _ = std::fs::remove_file(&path);
        session.clear_image();
        assert_eq!(session.image_frames, 0);
        assert!(session.image_original.is_none());
    }

    #[test]
    fn image_zoom_anchors_cursor_and_clamps() {
        // 100×100 图像在 100×100 视图内，光标 (25,25) 处放大 2 倍
        let (zoom, pan) = image_zoom_view(
            100.0,
            100.0,
            100,
            100,
            1.0,
            (0.0, 0.0),
            (25.0, 25.0),
            2.0,
        );
        assert!((zoom - 2.0).abs() < 1e-6);
        assert!((pan.0 - 25.0).abs() < 1e-6);
        assert!((pan.1 - 25.0).abs() < 1e-6);
        let scale = image_scale(100.0, 100.0, 100, 100, zoom);
        let offset = (100.0 - 100.0 * scale) / 2.0 + pan.0;
        assert!((offset + 25.0 * scale - 25.0).abs() < 1e-3);

        // 缩放范围 0.25..=32，平移不超出边界
        let (zoom, pan) = image_zoom_view(
            100.0,
            100.0,
            100,
            100,
            1.0,
            (0.0, 0.0),
            (100.0, 100.0),
            100.0,
        );
        assert_eq!(zoom, 32.0);
        assert!((pan.0 + 1550.0).abs() < 1e-3);
        let (zoom, pan) = image_zoom_view(
            100.0,
            100.0,
            100,
            100,
            1.0,
            (0.0, 0.0),
            (50.0, 50.0),
            0.001,
        );
        assert_eq!(zoom, 0.25);
        assert_eq!(pan, (0.0, 0.0));
    }

    #[test]
    fn log_selection_range_and_copy() {
        let mut session = Session::new(1, "测试".to_string());
        session.show_time = false;
        session.push_entry(EntryKind::Rx, b"one".to_vec(), None);
        session.push_entry(EntryKind::Rx, b"two".to_vec(), None);
        session.push_entry(EntryKind::Rx, b"three".to_vec(), None);
        let ids: Vec<u64> = session.rows.iter().map(|row| row.id).collect();
        assert_eq!(session.rows[0].text, "RX  one");
        assert_eq!(session.rows[1].text, "RX  two");
        assert_eq!(session.rows[2].text, "RX  three");

        // 反向跨行选区：首行从第 2 字节开始，末行到第 5 字节结束
        session.log_sel_anchor = Some(LogPos {
            row: ids[2],
            byte: 5,
        });
        session.log_sel_end = Some(LogPos {
            row: ids[0],
            byte: 2,
        });
        assert_eq!(session.selected_log_count(), 3);
        assert_eq!(session.copy_selected_text(), "  one\r\nRX  two\r\nRX  t");

        // 起止相同视为空选区
        session.log_sel_anchor = Some(LogPos {
            row: ids[0],
            byte: 4,
        });
        session.log_sel_end = Some(LogPos {
            row: ids[0],
            byte: 4,
        });
        assert_eq!(session.selected_log_count(), 0);
        assert_eq!(session.copy_selected_text(), "");

        // 单行内部分选择
        session.log_sel_anchor = Some(LogPos {
            row: ids[0],
            byte: 4,
        });
        session.log_sel_end = Some(LogPos {
            row: ids[0],
            byte: 7,
        });
        assert_eq!(session.selected_log_count(), 1);
        assert_eq!(session.copy_selected_text(), "one");

        session.clear_log_selection();
        assert_eq!(session.selected_log_count(), 0);
        session.select_all_log();
        assert_eq!(
            session.log_sel_anchor,
            Some(LogPos {
                row: ids[0],
                byte: 0
            })
        );
        assert_eq!(session.selected_log_count(), 3);
        assert_eq!(
            session.copy_selected_text(),
            "RX  one\r\nRX  two\r\nRX  three"
        );
    }

    #[test]
    fn log_selection_copies_partial_single_and_cross_row() {
        let mut session = Session::new(1, "测试".to_string());
        session.show_time = false;
        session.push_entry(EntryKind::Rx, "中文 abc".as_bytes().to_vec(), None);
        session.push_entry(EntryKind::Rx, b"second".to_vec(), None);
        let ids: Vec<u64> = session.rows.iter().map(|row| row.id).collect();
        let first = &session.rows[0].text;
        assert_eq!(first, "RX  中文 abc");

        // 跨行选择：首行取 UTF-8 字符边界后的部分，末行取开头部分
        let start = first.find('中').unwrap();
        let end = first.len();
        session.log_sel_anchor = Some(LogPos {
            row: ids[0],
            byte: start,
        });
        session.log_sel_end = Some(LogPos {
            row: ids[1],
            byte: 5,
        });
        assert_eq!(session.copy_selected_text(), "中文 abc\r\nRX  s");
        assert_eq!(session.selected_log_count(), 2);

        // 两端字节落在多字节字符中间时向前夹到字符边界
        session.log_sel_anchor = Some(LogPos {
            row: ids[0],
            byte: start + 1,
        });
        session.log_sel_end = Some(LogPos {
            row: ids[0],
            byte: end,
        });
        assert_eq!(session.copy_selected_text(), "中文 abc");
        assert_eq!(session.selected_log_count(), 1);
    }

    #[test]
    fn feeds_image_frames_across_chunks() {
        let mut session = Session::new(1, "测试".to_string());
        session.viz = VizMode::Image;
        session.image = ImageConfig {
            width: 2,
            height: 2,
            format: ImageFormat::Gray8,
        };
        session.on_rx(vec![1, 2], None);
        assert!(session.image_frame.is_empty());
        session.on_rx(vec![3, 4], None);
        assert_eq!(session.image_frame, vec![1, 2, 3, 4]);
        // 后续一次收到多帧时只保留最新完整帧
        session.on_rx(vec![5, 6, 7, 8, 9, 10, 11, 12], None);
        assert_eq!(session.image_frame, vec![9, 10, 11, 12]);
        assert_eq!(session.image_buf_len(), 0);
    }

    #[test]
    fn decodes_image_pixel_formats() {
        assert_eq!(
            image_pixel_rgb(&[200], ImageFormat::Gray8, 0),
            Some((200, 200, 200))
        );
        let red = 0xF800u16.to_le_bytes();
        assert_eq!(
            image_pixel_rgb(&red, ImageFormat::Rgb565, 0),
            Some((255, 0, 0))
        );
        assert_eq!(
            image_pixel_rgb(&[10, 20, 30], ImageFormat::Rgb888, 0),
            Some((10, 20, 30))
        );
        assert_eq!(image_pixel_rgb(&[1], ImageFormat::Rgb888, 0), None);
    }

    #[test]
    fn batch_lines_and_payloads() {
        let mut session = Session::new(1, "测试".to_string());
        session.batch_text = "AT+A\r\n\n  AT+B  \n".to_string();
        assert_eq!(
            session.batch_lines(),
            vec!["AT+A".to_string(), "AT+B".to_string()]
        );
        session.send_hex = true;
        session.line_ending = LineEnding::Lf;
        assert_eq!(session.build_payload_from("41 42").unwrap(), b"AB\n");
    }

    #[test]
    fn modbus_rx_feeds_notes_and_waveform() {
        let mut session = Session::new(1, "测试".to_string());
        session.protocol = Protocol::ModbusRtu;
        session.viz = VizMode::Curve;
        let mut resp = vec![1, 3, 4, 0, 1, 0, 2];
        crate::modbus::append_crc(&mut resp);
        session.on_rx(resp, None);
        assert_eq!(session.rows.len(), 2);
        assert!(session.rows[1].text.contains("Modbus 响应"));
        assert_eq!(session.wave.len(), 2);
        assert_eq!(session.rx_bytes, 9);
    }

    #[test]
    fn modbus_slave_responds_to_requests() {
        let mut session = Session::new(1, "测试".to_string());
        session.protocol = Protocol::ModbusRtu;
        session.modbus_slave = true;
        session.modbus_slave_regs_text = "0x1234, 7".to_string();
        session.apply_modbus_slave_data();
        assert!(session.modbus_slave_error.is_none());
        session.status = Status::Open("测试".to_string());
        let (tx, rx) = std::sync::mpsc::channel();
        session.cmd_tx = Some(tx);

        let req = crate::modbus::build_frame(1, 3, &[0, 0, 0, 2]);
        session.on_rx(req, None);
        match rx.try_recv().unwrap() {
            WorkerCmd::Write(data) => assert_eq!(
                data,
                crate::modbus::build_frame(1, 3, &[4, 0x12, 0x34, 0, 7])
            ),
            _ => panic!("应发送从站响应"),
        }
        assert_eq!(session.tx_bytes, 9);
        assert!(session.rows.iter().any(|row| row.text.contains("Modbus 请求")));
        assert!(!session.rows.iter().any(|row| row.text.contains("Modbus 响应")));

        // 地址不匹配时不回复，但仍记录请求
        let req = crate::modbus::build_frame(2, 3, &[0, 0, 0, 1]);
        session.on_rx(req, None);
        assert!(rx.try_recv().is_err());

        session.modbus_slave_regs_text = "bad".to_string();
        session.apply_modbus_slave_data();
        assert!(session.modbus_slave_error.is_some());
    }

    #[test]
    fn modbus_slave_echoes_diagnostics_and_reports_server_id() {
        let mut session = Session::new(1, "测试".to_string());
        session.protocol = Protocol::ModbusRtu;
        session.modbus_slave = true;
        session.status = Status::Open("测试".to_string());
        let (tx, rx) = std::sync::mpsc::channel();
        session.cmd_tx = Some(tx);

        // 08 子功能 0 回显请求
        let req = crate::modbus::build_frame(1, 0x08, &[0, 0, 0x12, 0x34]);
        session.on_rx(req.clone(), None);
        match rx.try_recv().unwrap() {
            WorkerCmd::Write(data) => assert_eq!(data, req),
            _ => panic!("应回显诊断请求"),
        }

        // 11 返回固定从站 ID 响应
        let req = crate::modbus::build_frame(1, 0x11, &[]);
        session.on_rx(req, None);
        match rx.try_recv().unwrap() {
            WorkerCmd::Write(data) => assert_eq!(
                data,
                crate::modbus::build_frame(1, 0x11, &[0x02, 0x01, 0xFF])
            ),
            _ => panic!("应发送报告从站 ID 响应"),
        }
    }

    #[test]
    fn modbus_slave_state_roundtrip_and_defaults() {
        let state: SessionState = serde_json::from_str(r#"{"title":"t"}"#).unwrap();
        assert!(!state.modbus_slave);
        assert_eq!(state.modbus_slave_addr, 1);
        assert!(state.modbus_slave_regs_text.is_empty());
        assert!(state.modbus_slave_coils_text.is_empty());

        let mut session = Session::new(1, "测试".to_string());
        session.modbus_slave = true;
        session.modbus_slave_addr = 5;
        session.modbus_slave_regs_text = "0x1234, 1".to_string();
        session.modbus_slave_coils_text = "1,0,1".to_string();
        let state = session.to_state();
        let mut restored = Session::new(2, "恢复".to_string());
        restored.apply_state(&state);
        assert!(restored.modbus_slave);
        assert_eq!(restored.modbus_slave_addr, 5);
        assert_eq!(restored.modbus_slave_regs_text, "0x1234, 1");
        assert_eq!(restored.modbus_slave_coils_text, "1,0,1");
        assert_eq!(restored.modbus_slave_store.registers[0], 0x1234);
        assert_eq!(restored.modbus_slave_store.registers[1], 1);
        assert_eq!(&restored.modbus_slave_store.coils[..3], &[true, false, true]);
        assert!(restored.modbus_slave_error.is_none());
    }

    #[test]
    fn modbus_table_apply_and_state_roundtrip() {
        let state: SessionState = serde_json::from_str(r#"{"title":"t"}"#).unwrap();
        assert!(!state.modbus_table_poll);
        assert_eq!(state.modbus_table_ms, 1000);
        assert!(state.modbus_table_text.is_empty());

        let mut session = Session::new(1, "测试".to_string());
        session.modbus_table_text = "1 3 0 2\n2,1,0x0010,8\n".to_string();
        session.apply_modbus_table();
        assert!(session.modbus_table_error.is_none());
        assert_eq!(session.modbus_table_entries.len(), 2);
        assert_eq!(session.modbus_table_entries[0].addr, 1);
        assert_eq!(session.modbus_table_entries[0].fc, 3);
        assert_eq!(session.modbus_table_entries[1].start, 0x10);
        assert_eq!(session.modbus_table_values.len(), 2);
        assert!(session.modbus_table_values.iter().all(Vec::is_empty));
        assert!(session.modbus_table_status.iter().all(String::is_empty));

        // 非法文本保留旧条目并记录错误
        session.modbus_table_text = "1 3 0 200\n1 1 0 1".to_string();
        session.apply_modbus_table();
        assert!(session
            .modbus_table_error
            .as_ref()
            .unwrap()
            .contains("第 1 行"));
        assert_eq!(session.modbus_table_entries.len(), 2);
        assert_eq!(session.modbus_table_entries[0].quantity, 2);

        session.modbus_table_poll = true;
        session.modbus_table_ms = 250;
        let state = session.to_state();
        let mut restored = Session::new(2, "恢复".to_string());
        restored.apply_state(&state);
        assert!(restored.modbus_table_poll);
        assert_eq!(restored.modbus_table_ms, 250);
        assert_eq!(restored.modbus_table_text, session.modbus_table_text);
        // 恢复的文本非法：空表并显示错误
        assert!(restored.modbus_table_error.is_some());
        assert!(restored.modbus_table_entries.is_empty());
    }

    #[test]
    fn modbus_table_on_rx_updates_values_and_error_status() {
        let mut session = Session::new(1, "测试".to_string());
        session.protocol = Protocol::ModbusRtu;
        session.modbus_table_text = "1 3 0 2\n1 1 0 4".to_string();
        session.apply_modbus_table();
        assert!(session.modbus_table_error.is_none());

        session.modbus_table_pending = Some(0);
        let resp = crate::modbus::build_frame(1, 3, &[4, 0, 0x2A, 0x12, 0x34]);
        session.on_rx(resp, None);
        assert_eq!(
            session.modbus_table_values[0],
            vec!["0x002A".to_string(), "0x1234".to_string()]
        );
        assert!(session.modbus_table_status[0].is_empty());
        assert!(session.rows.iter().any(|row| row.text.contains("Modbus 响应")));

        session.modbus_table_pending = Some(1);
        let exc = crate::modbus::build_frame(1, 0x81, &[2]);
        session.on_rx(exc, None);
        assert!(session.modbus_table_values[1].is_empty());
        assert!(session.modbus_table_status[1].contains("异常码 2"));
        assert!(session.modbus_table_status[1].contains("非法数据地址"));
    }

    #[test]
    fn modbus_table_tick_sends_in_order_and_guards() {
        let mut session = Session::new(1, "测试".to_string());
        session.protocol = Protocol::ModbusRtu;
        session.modbus_table_text = "1 3 0 1\n2 1 0 4".to_string();
        session.apply_modbus_table();
        session.modbus_table_poll = true;

        // 未打开连接时不轮询
        assert!(session.modbus_table_tick().is_none());

        session.status = Status::Open("测试".to_string());
        session.modbus_slave = true;
        assert!(session.modbus_table_tick().is_none());
        session.modbus_slave = false;

        // 首次调用只设定下次时间，不发送
        assert_eq!(
            session.modbus_table_tick(),
            Some((Duration::from_millis(1000), false))
        );
        assert_eq!(session.modbus_table_pending, None);

        let (tx, rx) = std::sync::mpsc::channel();
        session.cmd_tx = Some(tx);
        session.modbus_table_next = Some(Instant::now());
        assert_eq!(
            session.modbus_table_tick(),
            Some((Duration::from_millis(1000), true))
        );
        match rx.try_recv().unwrap() {
            WorkerCmd::Write(data) => {
                assert_eq!(data, crate::modbus::build_frame(1, 3, &[0, 0, 0, 1]))
            }
            _ => panic!("应发送第一条轮询请求"),
        }
        assert_eq!(session.modbus_table_pending, Some(0));
        assert_eq!(session.modbus_table_index, 1);

        session.modbus_table_next = Some(Instant::now());
        assert!(session.modbus_table_tick().is_some());
        match rx.try_recv().unwrap() {
            WorkerCmd::Write(data) => {
                assert_eq!(data, crate::modbus::build_frame(2, 1, &[0, 0, 0, 4]))
            }
            _ => panic!("应发送第二条轮询请求"),
        }
        assert_eq!(session.modbus_table_pending, Some(1));
        assert_eq!(session.modbus_table_index, 0);

        // 请求构造失败时写入状态并继续调度
        session.modbus_table_entries = vec![ModbusTableEntry {
            addr: 1,
            fc: 5,
            start: 0,
            quantity: 1,
        }];
        session.modbus_table_values = vec![Vec::new()];
        session.modbus_table_status = vec![String::new()];
        session.modbus_table_next = Some(Instant::now());
        assert!(session.modbus_table_tick().is_some());
        assert!(session.modbus_table_status[0].contains("不支持的功能码"));
        assert!(session.modbus_table_next.is_some());
    }

    #[test]
    fn apply_template_preserves_title_and_applies_settings() {
        let mut session = Session::new(1, "我的设备".to_string());
        session.custom_title = true;
        let mut state = SessionState::default();
        state.title = "模板标题".to_string();
        state.custom_title = false;
        state.protocol = Protocol::Custom;
        state.custom.frame_sep = "\\r\\n".to_string();
        state.batch_delay_ms = 123;
        session.apply_template(&state);
        assert_eq!(session.title, "我的设备");
        assert!(session.custom_title);
        assert_eq!(session.protocol, Protocol::Custom);
        assert_eq!(session.custom.frame_sep, "\\r\\n");
        assert_eq!(session.batch_delay_ms, 123);
        assert_eq!(session.status, Status::Closed);
        assert_eq!(session.custom_compiled.len(), 1);

        // 未自定义标题的会话同样保留原名称与标记
        let mut session = Session::new(2, "会话 2".to_string());
        state.protocol = Protocol::ModbusRtu;
        state.custom_title = true;
        state.title = "模板标题".to_string();
        session.apply_template(&state);
        assert_eq!(session.title, "会话 2");
        assert!(!session.custom_title);
        assert_eq!(session.protocol, Protocol::ModbusRtu);
    }

    #[test]
    fn custom_title_roundtrip_and_default() {
        let state: SessionState = serde_json::from_str(r#"{"title":"t"}"#).unwrap();
        assert!(!state.custom_title);

        let mut session = Session::new(1, "我的设备".to_string());
        session.custom_title = true;
        let state = session.to_state();
        assert!(state.custom_title);
        let mut restored = Session::new(2, "恢复".to_string());
        restored.apply_state(&state);
        assert!(restored.custom_title);
        assert_eq!(restored.title, "我的设备");
    }
    #[test]
    fn auto_reply_rules_match_and_queue() {
        let mut session = Session::new(1, "测试".to_string());
        session.auto_reply = true;
        session.auto_reply_rules = vec![
            AutoReplyRule {
                enabled: true,
                pattern: "at".to_string(),
                reply: "OK".to_string(),
                hex: false,
                delay_ms: 20,
            },
            AutoReplyRule {
                enabled: true,
                pattern: r"re:^TEMP:(\d+)$".to_string(),
                reply: "25.5".to_string(),
                hex: false,
                delay_ms: 0,
            },
        ];
        session.apply_auto_reply_rules();
        assert!(session.auto_reply_error.is_none());
        let compiled = session.auto_reply_compiled[1].as_ref();
        assert!(auto_reply_matches(&session.auto_reply_rules[1], compiled, "TEMP:42"));
        assert!(!auto_reply_matches(&session.auto_reply_rules[1], compiled, "HUMI:42"));
        assert!(auto_reply_matches(&session.auto_reply_rules[0], None, "AT+TEST"));

        session.auto_reply_check(b"at

");
        assert_eq!(session.auto_reply_queue.len(), 1);
        // 冷却时间内重复内容不会再次触发
        session.auto_reply_check(b"AT again");
        assert_eq!(session.auto_reply_queue.len(), 1);

        session.auto_reply_rules[0].pattern = "re:[".to_string();
        session.apply_auto_reply_rules();
        assert!(session.auto_reply_error.is_some());
    }

    #[test]
    fn auto_reply_state_roundtrip() {
        let mut session = Session::new(1, "测试".to_string());
        session.auto_reply = true;
        session.auto_reply_rules = vec![AutoReplyRule {
            enabled: true,
            pattern: "PING".to_string(),
            reply: "50 4F 4E 47".to_string(),
            hex: true,
            delay_ms: 5,
        }];
        let state = session.to_state();
        let mut restored = Session::new(2, "恢复".to_string());
        restored.apply_state(&state);
        assert!(restored.auto_reply);
        assert_eq!(restored.auto_reply_rules.len(), 1);
        assert_eq!(restored.auto_reply_rules[0].reply, "50 4F 4E 47");
        assert!(restored.auto_reply_rules[0].hex);
    }

    #[test]
    fn keyword_notify_sets_alert() {
        let mut session = Session::new(1, "测试".to_string());
        session.log_keywords = "ERR".to_string();
        session.keyword_notify = true;
        session.push_entry(EntryKind::Rx, b"ok".to_vec(), None);
        assert!(!session.keyword_alert);
        session.push_entry(EntryKind::Rx, b"ERROR happened".to_vec(), None);
        assert!(session.keyword_alert);
    }

    #[test]
    fn compressed_png_and_jpeg_decode() {
        let mut rgb = image::RgbImage::new(8, 8);
        for y in 0..8 {
            for x in 0..8 {
                rgb.put_pixel(x, y, image::Rgb([(x * 30) as u8, (y * 30) as u8, 128]));
            }
        }
        let mut png = Vec::new();
        image::DynamicImage::ImageRgb8(rgb.clone())
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        let mut session = Session::new(1, "图像".to_string());
        session.image.format = ImageFormat::Compressed;
        session.clear_image();
        // 分片喂入，验证跨包拼接与头部识别
        session.image_feed(&[0u8, 1, 2]);
        session.image_feed(&png[..12]);
        assert!(!session.image_has_frame());
        session.image_feed(&png[12..]);
        assert!(session.image_has_frame());
        assert_eq!(session.image_dims(), (8, 8));
        assert_eq!(
            image_pixel_rgb(&session.image_frame, session.image_effective_format(), 0),
            Some((0, 0, 128))
        );

        let mut jpeg = Vec::new();
        image::DynamicImage::ImageRgb8(rgb)
            .write_to(&mut std::io::Cursor::new(&mut jpeg), image::ImageFormat::Jpeg)
            .unwrap();
        session.clear_image();
        session.image_feed(&jpeg);
        assert!(session.image_has_frame());
        assert_eq!(session.image_dims(), (8, 8));
    }
    #[test]
    fn lua_script_hooks_transform_data() {
        use crate::script::ScriptEngine;
        let engine = ScriptEngine::new(
            r#"
            function _after_receive(data)
                log("len=" .. #data)
                send("ACK")
                return string.upper(data)
            end
            function _before_send(data)
                return data .. "!"
            end
            "#,
        )
        .unwrap();
        let mut data = b"hi".to_vec();
        let actions = engine.after_receive(&mut data).unwrap();
        assert_eq!(data, b"HI");
        assert_eq!(actions.notes, vec!["len=2".to_string()]);
        assert_eq!(actions.sends, vec![b"ACK".to_vec()]);
        assert_eq!(engine.before_send(b"x").unwrap(), Some(b"x!".to_vec()));
    }

    #[test]
    fn session_script_transforms_rx_and_reports_errors() {
        let mut session = Session::new(1, "脚本".to_string());
        session.script_source = r#"
            function _after_receive(data)
                return string.reverse(data)
            end
        "#
        .to_string();
        session.apply_script();
        assert!(session.script_error.is_none());
        session.script_enabled = true;
        session.on_rx(b"abc".to_vec(), None);
        assert_eq!(session.entries.back().unwrap().bytes, b"cba");

        session.script_source = "function _after_receive(".to_string();
        session.apply_script();
        assert!(session.script_error.is_some());
    }

    #[test]
    fn colored_highlight_rules_parse_and_apply() {
        let rules = parse_highlight_rules("error:red, warn:orange, info");
        assert_eq!(rules.len(), 3);
        assert_eq!(rules[0].color, HighlightColor::Red);
        assert_eq!(rules[1].color, HighlightColor::Orange);
        assert_eq!(rules[2].color, HighlightColor::Yellow);
        assert_eq!(
            format_highlight_rules(&rules),
            "error:red, warn:orange, info:yellow"
        );
        assert_eq!(
            keyword_highlight("error:red, info:green", "an ERROR happened"),
            Some(HighlightColor::Red)
        );
        assert_eq!(
            keyword_highlight("error:red, info:green", "info: ok"),
            Some(HighlightColor::Green)
        );
        assert_eq!(keyword_highlight("error:red", "nothing"), None);

        let mut session = Session::new(1, "测试".to_string());
        session.log_keywords = "error:red, warn:orange".to_string();
        session.push_entry(EntryKind::Rx, b"error 1".to_vec(), None);
        assert_eq!(session.rows[0].highlight_color, Some(HighlightColor::Red));
        session.push_entry(EntryKind::Rx, b"warning 2".to_vec(), None);
        assert_eq!(session.rows[1].highlight_color, Some(HighlightColor::Orange));
        session.rebuild_rows();
        assert_eq!(session.rows[0].highlight_color, Some(HighlightColor::Red));
        assert!(session.rows[0].highlight);
    }
    #[test]
    fn html_export_escapes_and_colors() {
        let mut session = Session::new(1, "会话 <1>".to_string());
        session.log_keywords = "err:red".to_string();
        session.push_entry(EntryKind::Rx, b"<tag> & \"q\" err".to_vec(), None);
        session.push_note("note <x>", EntryKind::Note);
        let html = session.export_log_html();
        assert!(html.contains("会话 &lt;1&gt;"));
        assert!(html.contains("&lt;tag&gt; &amp; &quot;q&quot; err"));
        assert!(html.contains("class=\"row rx hl-red\""));
        assert!(html.contains("class=\"row note\""));
        assert!(html.contains("</html>"));
        assert_eq!(html_escape("'"), "&#39;");
    }
    #[test]
    fn exports_curve_and_spectrum_svg() {
        let mut session = Session::new(1, "曲线 <1>".to_string());
        for i in 0..8 {
            session.wave.push((i as f32).sin());
        }
        let svg = session.export_curve_svg();
        assert!(svg.contains("<svg"));
        assert!(svg.contains("曲线 &lt;1&gt;"));
        assert!(svg.contains("<polyline"));
        assert!(svg.contains("points=\""));
        let spec = session.export_spectrum_svg();
        assert!(spec.contains("<svg"));
        assert!(spec.contains("Spectrum"));
        assert!(spec.contains("<polyline"));
        assert!(spec.contains("Peak"));
        let empty = Session::new(2, "空".to_string());
        assert!(empty.export_curve_svg().contains("No data"));
        assert!(empty.export_spectrum_svg().contains("No data"));
    }

    #[test]
    fn net_state_roundtrip_and_defaults() {
        use crate::transport::{NetConfig, NetMode};
        // 旧配置缺省 net 与已有 Kind 不受影响
        let state: SessionState = serde_json::from_str(r#"{"title":"t","kind":"Hid"}"#).unwrap();
        assert_eq!(state.kind, Kind::Hid);
        assert_eq!(state.net.mode, NetMode::TcpClient);
        assert_eq!(state.net.host, "127.0.0.1");
        assert_eq!(state.net.port, 8080);

        let mut session = Session::new(1, "网络".to_string());
        session.kind = Kind::Net;
        session.net = NetConfig {
            mode: NetMode::TcpServer,
            host: "0.0.0.0".to_string(),
            port: 9000,
        };
        let state = session.to_state();
        let json = serde_json::to_string(&state).unwrap();
        assert!(json.contains("\"kind\":\"Net\""));
        let mut restored = Session::new(2, "恢复".to_string());
        restored.apply_state(&state);
        assert_eq!(restored.kind, Kind::Net);
        assert_eq!(restored.net.mode, NetMode::TcpServer);
        assert_eq!(restored.net.host, "0.0.0.0");
        assert_eq!(restored.net.port, 9000);
    }

    fn wait_rows(session: &mut Session, needle: &str) -> bool {
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline {
            session.pump();
            if session.rows.iter().any(|row| row.text.contains(needle)) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        false
    }

    #[test]
    fn net_tcp_client_round_trip() {
        use crate::transport::NetMode;
        use std::io::{Read, Write};
        let wake: WakeSlot = std::sync::Arc::new(std::sync::Mutex::new(None));
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let mut session = Session::new(1, "客户端".to_string());
        session.kind = Kind::Net;
        session.net.mode = NetMode::TcpClient;
        session.net.host = "127.0.0.1".to_string();
        session.net.port = port;
        session.open_net(&wake);
        assert!(session.is_open());
        assert_eq!(session.title, format!("127.0.0.1:{port}"));

        let (mut peer, _) = listener.accept().unwrap();
        peer.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        assert!(session.send_chunk_raw(b"hello".to_vec()));
        let mut buf = [0u8; 5];
        peer.read_exact(&mut buf).unwrap();
        assert_eq!(&buf, b"hello");

        peer.write_all(b"world").unwrap();
        assert!(wait_rows(&mut session, "world"));

        session.close();
        assert!(!session.is_open());
    }

    #[test]
    fn net_tcp_server_accepts_client_and_exchanges() {
        use crate::transport::NetMode;
        use std::io::{Read, Write};
        let wake: WakeSlot = std::sync::Arc::new(std::sync::Mutex::new(None));
        // 先占用临时端口取得可用端口号
        let probe = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = probe.local_addr().unwrap().port();
        drop(probe);
        let mut session = Session::new(1, "服务端".to_string());
        session.kind = Kind::Net;
        session.net.mode = NetMode::TcpServer;
        session.net.host = "127.0.0.1".to_string();
        session.net.port = port;
        session.open_net(&wake);
        assert!(session.is_open());

        let mut client = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
        client
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        assert!(wait_rows(&mut session, "客户端已连接"));

        assert!(session.send_chunk_raw(b"ping".to_vec()));
        let mut buf = [0u8; 4];
        client.read_exact(&mut buf).unwrap();
        assert_eq!(&buf, b"ping");

        client.write_all(b"pong").unwrap();
        assert!(wait_rows(&mut session, "pong"));

        // 客户端断开后服务端保持监听，不进入关闭状态
        drop(client);
        assert!(wait_rows(&mut session, "客户端已断开"));
        assert!(session.is_open());
        assert!(session.send_chunk_raw(b"x".to_vec()));
        assert!(wait_rows(&mut session, "尚无客户端连接"));

        session.close();
    }

    #[test]
    fn net_udp_round_trip() {
        use crate::transport::NetMode;
        let wake: WakeSlot = std::sync::Arc::new(std::sync::Mutex::new(None));
        let remote = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
        let port = remote.local_addr().unwrap().port();
        remote
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        let mut session = Session::new(1, "UDP".to_string());
        session.kind = Kind::Net;
        session.net.mode = NetMode::Udp;
        session.net.host = "127.0.0.1".to_string();
        session.net.port = port;
        session.open_net(&wake);
        assert!(session.is_open());

        assert!(session.send_chunk_raw(b"udp-send".to_vec()));
        let mut buf = [0u8; 16];
        let (n, from) = remote.recv_from(&mut buf).unwrap();
        assert_eq!(&buf[..n], b"udp-send");

        remote.send_to(b"udp-recv", from).unwrap();
        assert!(wait_rows(&mut session, "udp-recv"));
        session.close();
    }

#[test]
fn template_queue_requires_open_session() {
    let mut session = Session::new(1, "模板".to_string());
    let err = session
        .queue_template_items(&[("AT".to_string(), 0, 1)])
        .unwrap_err();
    assert!(err.contains("未打开"));
    assert_eq!(session.template_queue_len(), 0);
    assert!(session.template_tick().is_none());
}
