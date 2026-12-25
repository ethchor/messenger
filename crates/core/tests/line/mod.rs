//! A line to the test server that can be cut, as when a phone loses its
//! signal, and mended.

use std::{
    net::{Shutdown, TcpListener, TcpStream},
    sync::{Arc, Mutex},
};

pub struct Line {
    pub url: String,
    /// The connections over it; `None` while it's cut.
    open: Arc<Mutex<Option<Vec<TcpStream>>>>,
}

impl Line {
    pub fn to(server_url: &str) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let server = server_url.trim_start_matches("http://").to_string();
        let open = Arc::new(Mutex::new(Some(Vec::new())));
        let line = open.clone();
        std::thread::spawn(move || {
            for near in listener.incoming().flatten() {
                let mut line = line.lock().unwrap();
                let (Some(open), Ok(far)) = (line.as_mut(), TcpStream::connect(&server)) else { continue };
                open.extend([near.try_clone().unwrap(), far.try_clone().unwrap()]);
                let back = (far.try_clone().unwrap(), near.try_clone().unwrap());
                for (mut from, mut to) in [(near, far), back] {
                    std::thread::spawn(move || {
                        let _ = std::io::copy(&mut from, &mut to);
                        let _ = to.shutdown(Shutdown::Both);
                    });
                }
            }
        });
        Self { url, open }
    }

    pub fn cut(&self) {
        for connection in self.open.lock().unwrap().take().into_iter().flatten() {
            let _ = connection.shutdown(Shutdown::Both);
        }
    }

    pub fn mend(&self) {
        self.open.lock().unwrap().get_or_insert_default();
    }
}
