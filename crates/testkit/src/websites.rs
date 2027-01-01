use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
};

use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};

/// Every `….test` is this one, and it remembers who was asked for what.
pub struct Websites {
    port: u16,
    heard: Arc<Mutex<Vec<String>>>,
}

impl Websites {
    /// Pages by path. `EVIL` and `GOOD` in them become the addresses of two sites. A page that starts with a name of
    /// a header sends that too.
    pub async fn new(pages: &[(&str, &str)]) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let filled = |page: &str| {
            page.replace("EVIL", &format!("http://evil.test:{port}"))
                .replace("GOOD", &format!("http://good.test:{port}"))
        };
        let pages: BTreeMap<String, String> =
            pages.iter().map(|(path, page)| ((*path).to_owned(), filled(page))).collect();
        let heard: Arc<Mutex<Vec<String>>> = Arc::default();
        let (pages, noted) = (Arc::new(pages), Arc::clone(&heard));
        tokio::spawn(async move {
            loop {
                let (mut stream, _) = listener.accept().await.unwrap();
                let (pages, heard) = (Arc::clone(&pages), Arc::clone(&noted));
                tokio::spawn(async move {
                    let mut request = vec![0; 16384];
                    let length = stream.read(&mut request).await.unwrap_or_default();
                    let request =
                        String::from_utf8_lossy(request.get(..length).unwrap_or_default()).into_owned();
                    let path = request.split(' ').nth(1).unwrap_or_default();
                    let host = request.lines().find_map(|line| line.strip_prefix("Host: "));
                    let name = host.unwrap_or_default().split('.').next().unwrap_or_default();
                    heard.lock().unwrap().push(format!("{name}{path}"));
                    let page = pages.get(path).map_or("", String::as_str);
                    let (headers, body) =
                        page.split_once("\n\n").unwrap_or(("Content-Type: text/html", page));
                    let status = if headers.contains("Location:") { "302 Found" } else { "200 OK" };
                    let length = body.len();
                    let answer = format!(
                        "HTTP/1.1 {status}\r\n{headers}\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n{body}"
                    );
                    stream.write_all(answer.as_bytes()).await.ok();
                });
            }
        });
        Self { port, heard }
    }

    pub fn at(&self, name: &str) -> String {
        format!("http://{name}.test:{}", self.port)
    }

    /// Without what browsers ask for by themselves.
    pub fn heard(&self, name: &str) -> Vec<String> {
        let heard = self.heard.lock().unwrap();
        let own =
            heard.iter().filter_map(|one| one.strip_prefix(name)).filter(|path| *path != "/favicon.ico");
        own.map(Into::into).collect()
    }
}
