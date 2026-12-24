//! 局域网日志分享：内嵌 HTTP 服务，把当前日志发布成链接供其他电脑用浏览器查看。

use std::collections::VecDeque;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream, UdpSocket};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const MAX_LINKS: usize = 8;

pub struct LogShare {
    port: u16,
    slots: Arc<Mutex<VecDeque<(String, String)>>>,
    sequence: Arc<Mutex<u32>>,
}

impl LogShare {
    pub fn start() -> Result<Self, String> {
        let listener = TcpListener::bind(("0.0.0.0", 0))
            .map_err(|e| format!("启动日志分享服务失败: {e}"))?;
        let port = listener
            .local_addr()
            .map_err(|e| format!("获取分享服务端口失败: {e}"))?
            .port();
        let slots: Arc<Mutex<VecDeque<(String, String)>>> = Arc::new(Mutex::new(VecDeque::new()));
        let server_slots = slots.clone();
        thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(stream) = stream else { continue };
                let slots = server_slots.clone();
                thread::spawn(move || handle(stream, slots));
            }
        });
        Ok(Self {
            port,
            slots,
            sequence: Arc::new(Mutex::new(0)),
        })
    }

    #[cfg(test)]
    fn port(&self) -> u16 {
        self.port
    }

    /// 发布一份日志，返回可访问的 URL。
    pub fn publish(&self, text: String) -> String {
        let token = self.next_token();
        if let Ok(mut slots) = self.slots.lock() {
            slots.push_front((token.clone(), text));
            slots.truncate(MAX_LINKS);
        }
        let host = local_ip().unwrap_or_else(|| "127.0.0.1".to_string());
        format!("http://{host}:{}/{token}", self.port)
    }

    fn next_token(&self) -> String {
        let mut sequence = self.sequence.lock().unwrap_or_else(|e| e.into_inner());
        *sequence = sequence.wrapping_add(1);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0);
        format!(
            "{:08x}",
            (nanos as u32) ^ sequence.wrapping_mul(0x9E37_79B9)
        )
    }
}

fn handle(mut stream: TcpStream, slots: Arc<Mutex<VecDeque<(String, String)>>>) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
    // 读完整请求头（到空行为止），避免一次 read 只收到半行导致路径解析失败
    let mut buf = Vec::new();
    let mut tmp = [0u8; 1024];
    loop {
        match stream.read(&mut tmp) {
            Ok(0) => break,
            Ok(n) => {
                buf.extend_from_slice(&tmp[..n]);
                if buf.windows(4).any(|window| window == b"\r\n\r\n") || buf.len() >= 8192 {
                    break;
                }
            }
            Err(_) => break,
        }
    }
    if buf.is_empty() {
        return;
    }
    let request = String::from_utf8_lossy(&buf);
    let path = request.split_whitespace().nth(1).unwrap_or("/");
    let token = path
        .trim_start_matches('/')
        .split(|c| c == '?' || c == '#')
        .next()
        .unwrap_or("");
    if token.is_empty() {
        respond(
            stream,
            "200 OK",
            "text/plain; charset=utf-8",
            "日志分享服务运行中：请在工具里点击“一键上传”生成链接。",
        );
        return;
    }
    let found = slots
        .lock()
        .ok()
        .and_then(|slots| slots.iter().find(|(t, _)| t == token).map(|(_, text)| text.clone()));
    match found {
        Some(text) => respond(stream, "200 OK", "text/plain; charset=utf-8", &text),
        None => respond(
            stream,
            "404 Not Found",
            "text/plain; charset=utf-8",
            "链接不存在或已更新",
        ),
    }
}

fn respond(mut stream: TcpStream, status: &str, content_type: &str, body: &str) {
    let header = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = stream.write_all(header.as_bytes());
    let _ = stream.write_all(body.as_bytes());
    let _ = stream.flush();
}

/// 通过默认路由推测本机局域网 IP（UDP connect 不会真的发包）。
fn local_ip() -> Option<String> {
    let socket = UdpSocket::bind("0.0.0.0:0").ok()?;
    socket.connect("8.8.8.8:80").ok()?;
    let ip = socket.local_addr().ok()?.ip();
    if ip.is_loopback() || ip.is_unspecified() {
        None
    } else {
        Some(ip.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shares_log_over_http() {
        let share = LogShare::start().unwrap();
        let url = share.publish("hello 日志".to_string());
        let token = url.rsplit('/').next().unwrap();
        let mut stream = TcpStream::connect(("127.0.0.1", share.port())).unwrap();
        write!(
            stream,
            "GET /{token} HTTP/1.1\r\nHost: test\r\nConnection: close\r\n\r\n"
        )
        .unwrap();
        let mut response = String::new();
        stream.read_to_string(&mut response).unwrap();
        assert!(response.contains("200 OK"));
        assert!(response.contains("hello 日志"));
    }
}
