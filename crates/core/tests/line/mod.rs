//! A line to the test server that can be cut, as when a phone loses its
//! signal, and mended.

// Not every test does everything with it.
#![allow(dead_code)]

use std::{
    io::{Read, Write},
    net::{Shutdown, TcpListener, TcpStream},
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc, Mutex,
    },
};

pub struct Line {
    pub url: String,
    /// The connections over it; `None` while it's cut.
    open: Arc<Mutex<Option<Vec<TcpStream>>>>,
    /// How many times the phone changed networks: a connection from before
    /// carries nothing any more, and nobody is told.
    networks: Arc<AtomicUsize>,
}

impl Line {
    pub fn to(server_url: &str) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let server = server_url.trim_start_matches("http://").to_string();
        let open = Arc::new(Mutex::new(Some(Vec::new())));
        let networks = Arc::new(AtomicUsize::new(0));
        let (line, network) = (open.clone(), networks.clone());
        std::thread::spawn(move || {
            for near in listener.incoming().flatten() {
                let mut line = line.lock().unwrap();
                let (Some(open), Ok(far)) = (line.as_mut(), TcpStream::connect(&server)) else { continue };
                open.extend([near.try_clone().unwrap(), far.try_clone().unwrap()]);
                let back = (far.try_clone().unwrap(), near.try_clone().unwrap());
                let began = network.load(Ordering::SeqCst);
                for (mut from, mut to) in [(near, far), back] {
                    let network = network.clone();
                    std::thread::spawn(move || {
                        let mut part = [0; 16 * 1024];
                        while let Ok(length @ 1..) = from.read(&mut part) {
                            if network.load(Ordering::SeqCst) != began {
                                continue;
                            }
                            if to.write_all(&part[..length]).is_err() {
                                break;
                            }
                        }
                        let _ = to.shutdown(Shutdown::Both);
                    });
                }
            }
        });
        Self { url, open, networks }
    }

    /// The phone is on another network: what's open leads nowhere now.
    pub fn change(&self) {
        self.networks.fetch_add(1, Ordering::SeqCst);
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
