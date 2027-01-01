//! A line to the test server that can be cut, as when a phone loses its
//! signal, and mended. It can be slow too, and counts what goes over it.

// Not every test does everything with it.
#![allow(dead_code)]

use std::{
    io::{Read, Write},
    net::{Shutdown, TcpListener, TcpStream},
    sync::{
        atomic::{AtomicU64, AtomicUsize, Ordering},
        mpsc, Arc, Mutex,
    },
    time::{Duration, Instant},
};

pub struct Line {
    pub url: String,
    /// The connections over it; `None` while it's cut.
    open: Arc<Mutex<Option<Vec<TcpStream>>>>,
    /// How many times the phone changed networks: a connection from before
    /// carries nothing any more, and nobody is told.
    networks: Arc<AtomicUsize>,
    /// How long it is to the server and back, in milliseconds.
    delay: Arc<AtomicU64>,
    /// How many connections were opened over it, and how many requests went.
    opened: Arc<AtomicUsize>,
    asked: Arc<AtomicUsize>,
}

impl Line {
    pub fn to(server_url: &str) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let server = server_url.trim_start_matches("http://").to_string();
        let open = Arc::new(Mutex::new(Some(Vec::new())));
        let (networks, delay) = <(Arc<AtomicUsize>, Arc<AtomicU64>)>::default();
        let (opened, asked) = <(Arc<AtomicUsize>, Arc<AtomicUsize>)>::default();
        let (line, network, late) = (open.clone(), networks.clone(), delay.clone());
        let (connections, count) = (opened.clone(), asked.clone());
        std::thread::spawn(move || {
            for near in listener.incoming().flatten() {
                let mut line = line.lock().unwrap();
                let (Some(open), Ok(far)) = (line.as_mut(), TcpStream::connect(&server)) else { continue };
                for end in [&near, &far] {
                    end.set_nodelay(true).unwrap();
                }
                open.extend([near.try_clone().unwrap(), far.try_clone().unwrap()]);
                let back = (far.try_clone().unwrap(), near.try_clone().unwrap());
                let began = network.load(Ordering::SeqCst);
                connections.fetch_add(1, Ordering::SeqCst);
                // Two trips before the first request can go, for TCP and TLS.
                let ready = Instant::now() + 2 * Duration::from_millis(late.load(Ordering::SeqCst));
                for ((mut from, mut to), is_answer) in [((near, far), false), (back, true)] {
                    let (network, late, count) = (network.clone(), late.clone(), count.clone());
                    // On a thread of its own, so what's late holds up nothing behind it.
                    let (arrives, parts) = mpsc::channel::<(Instant, Vec<u8>)>();
                    std::thread::spawn(move || {
                        for (at, part) in parts {
                            std::thread::sleep(at.saturating_duration_since(Instant::now()));
                            if to.write_all(&part).is_err() {
                                break;
                            }
                        }
                        let _ = to.shutdown(Shutdown::Both);
                    });
                    std::thread::spawn(move || {
                        let mut part = [0; 16 * 1024];
                        while let Ok(length @ 1..) = from.read(&mut part) {
                            if network.load(Ordering::SeqCst) != began {
                                continue;
                            }
                            let part = part[..length].to_vec();
                            let at = if is_answer {
                                Instant::now() + Duration::from_millis(late.load(Ordering::SeqCst))
                            } else {
                                let asks = ["GET ", "POST ", "PUT ", "DELETE "];
                                if asks.iter().any(|ask| part.starts_with(ask.as_bytes())) {
                                    count.fetch_add(1, Ordering::SeqCst);
                                }
                                ready
                            };
                            if arrives.send((at, part)).is_err() {
                                break;
                            }
                        }
                    });
                }
            }
        });
        Self { url, open, networks, delay, opened, asked }
    }

    /// From now on it's this long to the server and back, as if it were far
    /// away. A new connection takes two such trips more, as over HTTPS.
    pub fn slow_down(&self, delay: Duration) {
        self.delay.store(delay.as_millis() as u64, Ordering::SeqCst);
    }

    /// How many connections were opened over it so far.
    pub fn opened(&self) -> usize {
        self.opened.load(Ordering::SeqCst)
    }

    /// How many requests went over it so far.
    pub fn asked(&self) -> usize {
        self.asked.load(Ordering::SeqCst)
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
