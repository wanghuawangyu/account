//! 运行时配置：命令行参数优先于环境变量，缺省给本机单用户的安全默认值。

use std::net::{IpAddr, SocketAddr};
use std::path::PathBuf;

#[derive(Debug, Clone)]
pub struct Config {
    /// 监听地址，默认 127.0.0.1；需要手机/内网穿透访问时用 `--host 0.0.0.0`
    pub host: String,
    pub port: u16,
    pub db_path: PathBuf,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            host: "127.0.0.1".to_string(),
            port: 7575,
            db_path: PathBuf::from("data/family_account.db"),
        }
    }
}

impl Config {
    /// 解析顺序：命令行 > 环境变量 > 默认值。
    ///
    /// 支持：`--host`、`--port`、`--db`，以及
    /// `FA_HOST`、`FA_PORT`、`FA_DB`。
    pub fn load() -> Self {
        let mut cfg = Config::default();
        let mut args = std::env::args().skip(1);
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--host" => {
                    if let Some(v) = args.next() {
                        cfg.host = v;
                    }
                }
                "--port" => {
                    if let Some(v) = args.next() {
                        if let Ok(p) = v.parse() {
                            cfg.port = p;
                        }
                    }
                }
                "--db" => {
                    if let Some(v) = args.next() {
                        cfg.db_path = PathBuf::from(v);
                    }
                }
                _ => {}
            }
        }
        if let Ok(v) = std::env::var("FA_HOST") {
            if !v.is_empty() {
                cfg.host = v;
            }
        }
        if let Ok(v) = std::env::var("FA_PORT") {
            if let Ok(p) = v.parse() {
                cfg.port = p;
            }
        }
        if let Ok(v) = std::env::var("FA_DB") {
            if !v.is_empty() {
                cfg.db_path = PathBuf::from(v);
            }
        }
        cfg
    }

    pub fn bind_addr(&self) -> SocketAddr {
        let ip: IpAddr = self.host.parse().unwrap_or(IpAddr::from([127, 0, 0, 1]));
        SocketAddr::new(ip, self.port)
    }

    /// 本机访问地址，仅用于启动日志（监听 0.0.0.0 时仍给出回环地址）
    pub fn local_url(&self) -> String {
        format!("http://127.0.0.1:{}/", self.port)
    }
}
