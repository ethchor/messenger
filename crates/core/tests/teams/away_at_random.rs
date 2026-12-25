//! Devices go off and come back as they please, while people and chats change
//! and the server forgets. In the end every device has to be wherever the
//! others of its account are, and hear and say what they do.
//!
//! What goes wrong names its game, and tells what happened in it:
//! `AWAY_GAMES=17..18` plays that one again, `AWAY_GAMES=1..200` many.

use std::collections::BTreeSet;

use super::{
    back::{epoch, stands},
    directs::forget,
    disappearing::DAY,
    rules::at_once,
    *,
};

const NAMES: [&str; 4] = ["alice", "bob", "carol", "dave"];

/// The same throws for the same game.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: usize) -> usize {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        (self.0.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 33) as usize % sides
    }

    fn pick<T: Clone>(&mut self, from: &[T]) -> Option<T> {
        (!from.is_empty()).then(|| from[self.roll(from.len())].clone())
    }
}

struct Device {
    name: String,
    /// Whose it is.
    person: usize,
    client: Client,
    on: bool,
}

impl Device {
    /// The chats it takes itself to be in.
    fn chats(&self) -> Vec<messenger_core::ConversationSummary> {
        let mut chats = self.client.conversations().unwrap();
        chats.retain(|c| c.active && !c.fell_behind);
        // In the same order in each game.
        chats.sort_by_key(|c| c.title.clone());
        chats
    }

    fn look(&self) {
        self.client.sync(0).unwrap_or_else(|e| panic!("{}: {e}", self.name));
    }
}

/// How it went. Much isn't possible when someone was away; anything else that
/// goes wrong is a mistake.
fn went(outcome: Result<(), Error>) -> &'static str {
    match outcome {
        Ok(()) => "",
        Err(
            Error::FellBehind
            | Error::NotAllowed(_)
            | Error::NotAMember
            | Error::Server { status: 502, .. }
            | Error::ConversationNotFound
            | Error::InvalidInput(_),
        ) => " (couldn't)",
        Err(e) => panic!("{e}"),
    }
}

struct Game {
    net: Net,
    dice: Dice,
    devices: Vec<Device>,
    count: usize,
    /// How much time has passed.
    passed: i64,
    log: Vec<String>,
}

impl Drop for Game {
    fn drop(&mut self) {
        if std::thread::panicking() {
            println!("{}", self.log.join("\n"));
        }
    }
}

impl Game {
    fn new(number: u64) -> Self {
        let has_rules = number % 3 == 0;
        let net = if has_rules { Net::with_rules() } else { Net::new() };
        let devices = NAMES.iter().enumerate().map(|(person, name)| {
            let client = net.register(name);
            Device { name: name.to_string(), person, client, on: true }
        });
        let (devices, dice) = (devices.collect(), Dice(number.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1));
        let mut game = Self { net, dice, devices, count: 0, passed: 0, log: vec![format!("game {number}")] };
        for person in [0, 1] {
            game.link(person);
        }
        let (alice, bob) = (&game.devices[0].client, &game.devices[1].client);
        let group = alice.create_group("Design", &["bob".into(), "carol".into()], "").unwrap();
        bob.create_group("Trip", &["alice".into(), "dave".into()], "").unwrap();
        alice.start_direct_chat("bob").unwrap();
        alice.start_direct_chat("carol").unwrap();
        game.settle(4);
        if has_rules {
            game.devices[0].client.set_admin(&group, "alice", true).unwrap();
            game.devices[0].client.set_permission(&group, Permission::Add, true).unwrap();
            game.settle(3);
        }
        game
    }

    /// Links another device, through `by`.
    fn link(&mut self, by: usize) {
        self.count += 1;
        let person = self.devices[by].person;
        let name = format!("{}-{}", NAMES[person], self.count);
        let client = self.net.open(&name);
        client.skip_time(self.passed);
        let code = client.begin_link(&name).unwrap();
        self.devices[by].client.approve_link(&code, self.dice.roll(3) > 0).unwrap();
        assert!(client.finish_link().unwrap());
        self.devices.push(Device { name, person, client, on: true });
    }

    fn of(&self, person: usize) -> Vec<usize> {
        (0..self.devices.len()).filter(|d| self.devices[*d].person == person).collect()
    }

    /// Those that are on look a few times.
    fn settle(&self, times: usize) {
        for _ in 0..times {
            self.devices.iter().filter(|d| d.on).for_each(Device::look);
        }
    }

    fn skip(&mut self, ms: i64) {
        self.passed += ms;
        for device in &self.devices {
            device.client.skip_time(ms);
        }
    }

    /// Where someone's devices stand, for when that isn't as it should be.
    fn tell(&self, person: usize) {
        for device in self.of(person).into_iter().map(|d| &self.devices[d]) {
            println!("{}{}", device.name, if device.on { "" } else { " (off)" });
            for chat in device.client.conversations().unwrap() {
                println!("  {} {}: {}", chat.id, chat.title, stands(&device.client, &chat.id));
            }
        }
    }

    /// Whether a device is on, and in every chat the others of its account
    /// are in. Those that are off may not know yet what they missed.
    fn has_all(&self, device: usize) -> bool {
        let is_in = |d: &Device| -> BTreeSet<String> { d.chats().into_iter().map(|c| c.id).collect() };
        let (this, its_own) = (&self.devices[device], is_in(&self.devices[device]));
        let mut others = self.devices.iter().filter(|d| d.person == this.person && d.on);
        this.on && others.all(|other| is_in(other).is_subset(&its_own))
    }

    /// Someone does something, mostly on a device that's on.
    fn step(&mut self) {
        let offline = self.dice.roll(8) == 0;
        let who: Vec<usize> = (0..self.devices.len()).filter(|d| self.devices[*d].on != offline).collect();
        let Some(by) = self.dice.pick(&who) else { return };
        let (person, name) = (self.devices[by].person, self.devices[by].name.clone());
        let me = NAMES[person];
        let Some(chat) = self.dice.pick(&self.devices[by].chats()) else { return };
        let (id, is_group) = (&chat.id, chat.kind == ConversationKind::Group);
        let (what, chance) = (self.dice.roll(13), self.dice.roll(1000));
        // What we do with chats goes by who said it last, so not two of our
        // devices at once.
        let alone = matches!(what, 6..=8);
        if offline && what > 5 {
            return;
        }
        if alone {
            self.settle(3);
        }
        self.count += 1;
        let client = &self.devices[by].client;
        // It may have gone on as another chat by now.
        let Ok(chat) = client.conversation(id) else { return };
        let mut members: Vec<String> = client.members(id).unwrap().into_iter().map(|m| m.username).collect();
        members.sort();
        let act = |act: &dyn Fn() -> Result<(), Error>| {
            if offline {
                let mut outcome = Ok(());
                at_once(&self.net, || outcome = act());
                went(outcome)
            } else {
                went(act())
            }
        };
        let done = match what {
            0 | 1 if is_group => {
                let done = act(&|| client.rename_group(id, &format!("Group {}", self.count)));
                format!("renames{done}")
            }
            2 if is_group && members.len() > 2 => {
                let others: Vec<_> = members.into_iter().filter(|m| m != me).collect();
                let who = &others[chance % others.len()];
                format!("removes {who}{} from", act(&|| client.remove_member(id, who)))
            }
            3 | 4 if is_group => {
                let Some(who) = NAMES.iter().find(|name| !members.iter().any(|m| m == *name)) else { return };
                format!("adds {who}{} to", act(&|| client.add_members(id, &[who.to_string()])))
            }
            5 if is_group && chance < 300 => format!("leaves{}", act(&|| client.leave_conversation(id))),
            6 => format!("locks or unlocks{}", act(&|| client.set_locked(id, !chat.locked))),
            7 => format!("archives or gets back{}", act(&|| client.set_archived(id, !chat.archived))),
            8 if me != "dave" => {
                let blocks = !client.blocked_users().unwrap().contains(&"dave".to_string());
                client.set_blocked("dave", blocks).unwrap();
                format!("{} dave, and looks at", if blocks { "blocks" } else { "unblocks" })
            }
            9 if person < 2 && self.of(person).len() < 4 => {
                self.link(by);
                "links a device, and looks at".into()
            }
            10 if person < 2 => {
                // Never one that still has to bring in another it approved,
                // nor the last one that has everything.
                self.settle(3);
                let ours = self.of(person);
                let whole: Vec<usize> = ours.iter().copied().filter(|d| self.has_all(*d)).collect();
                let may_go: Vec<usize> = ours.into_iter().filter(|d| *d != by && whole != [*d]).collect();
                let Some(going) = self.dice.pick(&may_go) else { return };
                let going = self.devices.remove(going);
                let client = &self.devices.iter().find(|d| d.name == name).unwrap().client;
                // The first one has no name of ours.
                let is_it = |d: &str| d == going.name || (!d.contains('-') && !going.name.contains('-'));
                let device = client.devices().unwrap().into_iter().find(|d| is_it(&d.name)).unwrap();
                client.remove_device(&device.device_id).unwrap();
                format!("removes {}, and looks at", going.name)
            }
            11 if chance < 400 => {
                let who = NAMES[chance % NAMES.len()];
                let done = act(&|| client.start_direct_chat(who).map(|_| ()));
                format!("starts a chat with {who}{done}, and looks at")
            }
            _ => format!("writes{} in", act(&|| client.send_text(id, &self.count.to_string(), None).map(|_| ()))),
        };
        let offline = if offline { " (offline)" } else { "" };
        self.log.push(format!("  {}: {name}{offline} {done} {}", self.count, chat.title));
        if alone {
            self.settle(3);
        }
    }

    /// Some weeks in which some devices are off, though never all that have
    /// everything. After that the server has forgotten what was in them.
    fn weeks(&mut self) {
        let mut comes_on = Vec::new();
        for (person, name) in NAMES.iter().enumerate() {
            let ours = self.of(person);
            let whole: Vec<usize> = ours.iter().copied().filter(|d| self.has_all(*d)).collect();
            let keeper = self.dice.pick(&whole).unwrap_or_else(|| {
                self.tell(person);
                panic!("no device has all of {name}'s chats")
            });
            for device in ours {
                let on = device == keeper || self.dice.roll(2) == 0;
                if on && !self.devices[device].on {
                    comes_on.push(device);
                }
                self.devices[device].on = on;
            }
        }
        let off: Vec<&str> = self.devices.iter().filter(|d| !d.on).map(|d| d.name.as_str()).collect();
        self.log.push(format!("some weeks with {off:?} off"));
        for device in comes_on {
            let device = &self.devices[device];
            device.look();
            // Some don't wait to be let back in.
            for chat in device.client.conversations().unwrap() {
                if chat.kind == ConversationKind::Direct && chat.fell_behind && self.dice.roll(3) == 0 {
                    device.client.start_over(&chat.id).unwrap();
                    self.log.push(format!("  {} starts the chat with {} again", device.name, chat.title));
                }
            }
        }
        for _ in 0..3 + self.dice.roll(8) {
            self.step();
            match self.dice.roll(3) {
                0 => {}
                1 => {
                    let on: Vec<usize> = (0..self.devices.len()).filter(|d| self.devices[*d].on).collect();
                    let looks = self.dice.pick(&on).unwrap();
                    self.devices[looks].look();
                }
                _ => self.settle(3),
            }
        }
        self.settle(4);
        self.skip(2 * HOUR);
        self.settle(4);
        forget(&self.net);
        self.skip(31 * DAY);
    }

    /// Everyone's devices are on again, for as long as it takes. Returns how
    /// many days that was.
    fn come_back(&mut self) -> usize {
        for device in &mut self.devices {
            device.on = true;
        }
        self.log.push("everyone comes back".into());
        self.settle(6);
        for days in 0..20 {
            if (0..self.devices.len()).all(|d| self.has_all(d)) {
                return days;
            }
            self.skip(DAY);
            self.settle(4);
        }
        20
    }

    fn check(&self) {
        for person in 0..NAMES.len() {
            let ours: Vec<&Device> = self.of(person).into_iter().map(|d| &self.devices[d]).collect();
            for device in &ours {
                let blocked = |d: &Device| d.client.blocked_users().unwrap();
                assert_eq!(blocked(device), blocked(ours[0]), "{}", device.name);
                // One chat with each person, and the same one.
                let direct = |d: &Device| -> BTreeSet<(String, String)> {
                    let chats = d.chats().into_iter().filter(|c| c.kind == ConversationKind::Direct);
                    chats.map(|c| (c.title, c.id)).collect()
                };
                assert_eq!(direct(device), direct(ours[0]), "{}", device.name);
            }
            ours[0].client.set_blocked("dave", false).unwrap();
        }
        self.settle(4);
        let chats = self.devices.iter().flat_map(|d| d.client.conversations().unwrap());
        for chat in chats.map(|c| c.id).collect::<BTreeSet<String>>() {
            let mut inside: Vec<&Device> = Vec::new();
            for (person, name) in NAMES.iter().enumerate() {
                let ours: Vec<&Device> = self.of(person).into_iter().map(|d| &self.devices[d]).collect();
                let at: Vec<&str> = ours.iter().map(|d| stands(&d.client, &chat)).collect();
                if at.contains(&"in") {
                    if !at.iter().all(|s| *s == "in") {
                        self.tell(person);
                        panic!("{name} in {chat}: {at:?}");
                    }
                    let looks = |d: &Device| {
                        let c = d.client.conversation(&chat).unwrap();
                        (c.title, c.locked, c.archived)
                    };
                    assert!(ours.iter().all(|d| looks(d) == looks(ours[0])), "{name} in {chat}");
                    inside.extend(ours);
                }
            }
            let members = |d: &Device| -> BTreeSet<String> {
                d.client.members(&chat).unwrap().into_iter().map(|m| m.username).collect()
            };
            for device in &inside {
                assert_eq!(epoch(&device.client, &chat), epoch(&inside[0].client, &chat), "{}", device.name);
                assert_eq!(members(device), members(inside[0]), "{}", device.name);
                device.client.send_text(&chat, &format!("from {}", device.name), None).unwrap();
            }
            self.settle(4);
            for device in &inside {
                let heard = said(&device.client, &chat);
                for other in &inside {
                    let text = format!("from {}", other.name);
                    assert!(heard.contains(&text), "{} didn't hear {} in {chat}", device.name, other.name);
                }
            }
        }
    }
}

#[test]
fn devices_come_back_whatever_happened() {
    let games = std::env::var("AWAY_GAMES").unwrap_or_else(|_| "1..4".into());
    let (from, to) = games.split_once("..").unwrap();
    for number in from.parse().unwrap()..to.parse().unwrap() {
        let mut game = Game::new(number);
        for _ in 0..6 {
            game.weeks();
        }
        println!("game {number}: everyone was back after {} days", game.come_back());
        game.check();
    }
}
