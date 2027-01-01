//! A line to the test server that can be cut, as when a phone loses its
//! signal, and mended. It can be slow too, and counts what's asked over it.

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
    /// How long each answer takes to get here, in milliseconds.
    delay: Arc<AtomicU64>,
    /// How many requests went over it.
    asked: Arc<AtomicUsize>,
}

impl Line {
    pub fn to(server_url: &str) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let server = server_url.trim_start_matches("http://").to_string();
        let open = Arc::new(Mutex::new(Some(Vec::new())));
        let (networks, delay, asked) = <(Arc<AtomicUsize>, Arc<AtomicU64>, Arc<AtomicUsize>)>::default();
        let (line, network, late, count) = (open.clone(), networks.clone(), delay.clone(), asked.clone());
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
                            let mut at = Instant::now();
                            if is_answer {
                                at += Duration::from_millis(late.load(Ordering::SeqCst));
                            } else if [b"GET ".as_slice(), b"POST ", b"PUT ", b"DELETE "]
                                .iter()
                                .any(|m| part.starts_with(m))
                            {
                                count.fetch_add(1, Ordering::SeqCst);
                            }
                            if arrives.send((at, part)).is_err() {
                                break;
                            }
                        }
                    });
                }
            }
        });
        Self { url, open, networks, delay, asked }
    }

    /// From now on each answer takes this long, as from a server far away.
    pub fn slow_down(&self, delay: Duration) {
        self.delay.store(delay.as_millis() as u64, Ordering::SeqCst);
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
