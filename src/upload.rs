//! 通过 HTTP 接口上传日志文件（multipart/form-data，字段名 file）。

use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub fn build_multipart(boundary: &str, filename: &str, content: &[u8], content_type: &str) -> Vec<u8> {
    let mut body = Vec::with_capacity(content.len() + 256);
    body.extend_from_slice(
        format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{filename}\"\r\nContent-Type: {content_type}\r\n\r\n"
        )
        .as_bytes(),
    );
    body.extend_from_slice(content);
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    body
}

/// 把内容作为文件字段上传到指定接口，返回响应体文本（2xx 视为成功）。
pub fn post_file(url: &str, filename: &str, content: &[u8], content_type: &str) -> Result<String, String> {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let boundary = format!("----serialportassistant{nanos:x}");
    let body = build_multipart(&boundary, filename, content, content_type);
    let agent = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(5))
        .timeout(Duration::from_secs(15))
        .build();
    let response = agent
        .post(url)
        .set("Content-Type", &format!("multipart/form-data; boundary={boundary}"))
        .send_bytes(&body);
    match response {
        Ok(resp) => {
            let status = resp.status();
            let text = resp.into_string().unwrap_or_default();
            if (200..300).contains(&status) {
                Ok(text)
            } else {
                Err(format!("上传失败: HTTP {status} {}", clip(&text)))
            }
        }
        Err(ureq::Error::Status(code, resp)) => {
            let text = resp.into_string().unwrap_or_default();
            Err(format!("上传失败: HTTP {code} {}", clip(&text)))
        }
        Err(e) => Err(format!("上传失败: {e}")),
    }
}

fn clip(text: &str) -> String {
    let trimmed = text.trim();
    if trimmed.chars().count() > 200 {
        trimmed.chars().take(200).collect::<String>() + "…"
    } else {
        trimmed.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::thread;

    #[test]
    fn multipart_body_contains_file_part() {
        let body = build_multipart("BOUND", "serial_log.txt", b"hello log", "text/plain");
        let text = String::from_utf8(body).unwrap();
        assert!(text.starts_with("--BOUND\r\n"));
        assert!(text.contains("name=\"file\"; filename=\"serial_log.txt\""));
        assert!(text.contains("Content-Type: text/plain\r\n\r\nhello log\r\n"));
        assert!(text.ends_with("--BOUND--\r\n"));
    }

    #[test]
    fn posts_file_to_endpoint() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let handle = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut buf = Vec::new();
            let mut tmp = [0u8; 4096];
            loop {
                let n = stream.read(&mut tmp).unwrap();
                if n == 0 {
                    break;
                }
                buf.extend_from_slice(&tmp[..n]);
                if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                    let header = String::from_utf8_lossy(&buf[..pos]).to_lowercase();
                    let len = header
                        .lines()
                        .find_map(|line| {
                            line.strip_prefix("content-length:")
                                .and_then(|v| v.trim().parse::<usize>().ok())
                        })
                        .unwrap_or(0);
                    if buf.len() >= pos + 4 + len {
                        break;
                    }
                }
            }
            let body = "http://ok/abc/log";
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            )
            .unwrap();
            stream.flush().unwrap();
            String::from_utf8_lossy(&buf).into_owned()
        });
        let url = format!("http://127.0.0.1:{port}/upload");
        let body = post_file(&url, "serial_log.txt", b"hello log", "text/plain").unwrap();
        assert_eq!(body, "http://ok/abc/log");
        let request = handle.join().unwrap();
        assert!(request.contains("POST /upload"));
        assert!(request.contains("filename=\"serial_log.txt\""));
        assert!(request.contains("hello log"));
    }
}
