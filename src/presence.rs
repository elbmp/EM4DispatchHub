//! What Discord shows below the player's name. Goes to the Discord on this machine only, through
//! the pipe it opens for that: https://docs.discord.com/developers/topics/rpc

use std::fs::{File, OpenOptions};
use std::io::{self, Read, Write};
use std::sync::{Arc, Mutex, Once};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::adapter::log_error;

/// The application the login with Discord runs under; its name is what one "plays".
const APP: &str = "1578773436640137238";
const HELLO: u32 = 0;
const FRAME: u32 = 1;
const CLOSE: u32 = 2;
const PING: u32 = 3;
const PONG: u32 = 4;
/// Discord takes five changes in 20 seconds.
const PAUSE: Duration = Duration::from_secs(5);
/// Also finds a Discord that started later or anew.
const REPEAT: Duration = Duration::from_secs(60);
/// How many EM4 lets into a round.
const SEATS: usize = 4;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Presence {
    pub game: String,
    pub icon: Option<String>,
    /// Unix seconds.
    pub since: i64,
    /// Players in the round, for its host.
    pub players: Option<usize>,
    /// Joined someone else's round.
    pub guest: bool,
    /// Whoever sees the profile can join through it.
    pub invite: Option<String>,
}

pub type Wanted = Arc<Mutex<Option<Presence>>>;

impl Presence {
    fn activity(&self) -> Value {
        let state = match (self.players, self.guest) {
            (Some(1), _) => "Wartet auf Mitspieler",
            (Some(_), _) | (_, true) => "Im Mehrspieler",
            _ => "Im Einsatz",
        };
        // Its second line in the list of members: the mod instead of the hub.
        let mut activity = json!({ "type": 0, "status_display_type": 2, "details": self.game, "state": state, "timestamps": { "start": self.since } });
        if let Some(players) = self.players {
            activity["party"] = json!({ "id": format!("em4-{}", std::process::id()), "size": [players.min(SEATS), SEATS] });
        }
        if let Some(icon) = &self.icon {
            activity["assets"] = json!({ "large_image": icon, "large_text": self.game });
        }
        if let Some(link) = &self.invite {
            activity["buttons"] = json!([{ "label": "Mitspielen", "url": link }]);
        }
        activity
    }
}

fn send(pipe: &mut impl Write, kind: u32, body: &Value) -> io::Result<()> {
    let body = body.to_string();
    let head = [kind.to_le_bytes(), (body.len() as u32).to_le_bytes()].concat();
    // In one piece, Discord reads a message at a time.
    pipe.write_all(&[&head, body.as_bytes()].concat())
}

/// The next answer. Discord may ask in between whether someone is still there.
fn answer(pipe: &mut (impl Read + Write)) -> io::Result<Value> {
    loop {
        let (mut kind, mut len) = ([0; 4], [0; 4]);
        pipe.read_exact(&mut kind)?;
        pipe.read_exact(&mut len)?;
        let len = u32::from_le_bytes(len);
        if len > 1024 * 1024 {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let mut body = vec![0; len as usize];
        pipe.read_exact(&mut body)?;
        let body = serde_json::from_slice(&body).unwrap_or(Value::Null);
        match u32::from_le_bytes(kind) {
            FRAME => return Ok(body),
            PING => send(pipe, PONG, &body)?,
            CLOSE => return Err(io::ErrorKind::ConnectionAborted.into()),
            _ => {}
        }
    }
}

fn greet(pipe: &mut (impl Read + Write)) -> io::Result<()> {
    send(pipe, HELLO, &json!({ "v": 1, "client_id": APP }))?;
    answer(pipe).map(|_| ())
}

fn show(pipe: &mut (impl Read + Write), presence: Option<&Presence>) -> io::Result<()> {
    let args = json!({ "pid": std::process::id(), "activity": presence.map(Presence::activity) });
    send(pipe, FRAME, &json!({ "cmd": "SET_ACTIVITY", "args": args, "nonce": "1" }))?;
    let said = answer(pipe)?;
    if said["evt"] == "ERROR" {
        static ONCE: Once = Once::new();
        ONCE.call_once(|| log_error(&format!("Discord-Status abgelehnt: {}", said["data"]["message"])));
    }
    Ok(())
}

fn open() -> Option<File> {
    let mut pipe = (0..10).find_map(|i| OpenOptions::new().read(true).write(true).open(format!(r"\\.\pipe\discord-ipc-{i}")).ok())?;
    greet(&mut pipe).ok().map(|()| pipe)
}

/// Keeps Discord at what is wanted. In a thread of its own, because Discord may take its time to
/// answer. Without Discord nothing happens, and when the hub closes Discord clears it itself.
pub fn start() -> Wanted {
    let wanted = Wanted::default();
    let shared = wanted.clone();
    std::thread::spawn(move || {
        let (mut pipe, mut shown, mut at) = (None, None, Instant::now());
        loop {
            std::thread::sleep(PAUSE);
            let want: Option<Presence> = shared.lock().unwrap().clone();
            if want == shown && (want.is_none() || at.elapsed() < REPEAT) {
                continue;
            }
            if pipe.is_none() {
                pipe = open();
            }
            // Tries anew later if it failed.
            pipe = pipe.and_then(|mut pipe| show(&mut pipe, want.as_ref()).ok().map(|()| pipe)).filter(|_| want.is_some());
            (shown, at) = (want, Instant::now());
        }
    });
    wanted
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Discord's side: what it says is laid out before, what it hears is kept.
    struct Discord {
        says: io::Cursor<Vec<u8>>,
        hears: Vec<u8>,
    }

    impl Read for Discord {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            self.says.read(buf)
        }
    }

    impl Write for Discord {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.hears.write(buf)
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    fn discord(says: &[(u32, Value)]) -> Discord {
        let mut all = Vec::new();
        says.iter().for_each(|(kind, body)| send(&mut all, *kind, body).unwrap());
        Discord { says: io::Cursor::new(all), hears: Vec::new() }
    }

    fn heard(mut bytes: &[u8]) -> Vec<(u32, Value)> {
        let mut all = Vec::new();
        while !bytes.is_empty() {
            let number = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());
            let (kind, end) = (number(0), 8 + number(4) as usize);
            all.push((kind, serde_json::from_slice(&bytes[8..end]).unwrap()));
            bytes = &bytes[end..];
        }
        all
    }

    #[test]
    fn discord_hears_what_is_played() {
        let mut pipe = discord(&[(FRAME, json!({ "evt": "READY" })), (PING, json!({ "n": 7 })), (FRAME, json!({})), (FRAME, json!({})), (CLOSE, json!({}))]);
        let presence = Presence { game: "Elbstadt 0.7.2".into(), since: 1_800_000_000, players: Some(2), ..Default::default() };
        greet(&mut pipe).unwrap();
        show(&mut pipe, Some(&presence)).unwrap();
        show(&mut pipe, None).unwrap();
        assert!(show(&mut pipe, None).is_err(), "Discord closed");
        let heard = heard(&pipe.hears);
        assert_eq!(heard[0], (HELLO, json!({ "v": 1, "client_id": APP })));
        let activity = &heard[1].1["args"]["activity"];
        assert_eq!((heard[1].0, &activity["details"], &activity["party"]["size"]), (FRAME, &json!("Elbstadt 0.7.2"), &json!([2, 4])));
        assert!(activity["buttons"].is_null() && activity["assets"].is_null(), "only what was given");
        assert_eq!(heard[2], (PONG, json!({ "n": 7 })));
        assert!(heard[3].1["args"]["activity"].is_null(), "and when it is over");
    }

    #[test]
    fn the_state_fits_the_round() {
        let state = |players, guest| Presence { players, guest, ..Default::default() }.activity()["state"].as_str().unwrap().to_string();
        assert_eq!([state(None, false), state(Some(1), false), state(Some(3), false), state(None, true)], ["Im Einsatz", "Wartet auf Mitspieler", "Im Mehrspieler", "Im Mehrspieler"]);
        let open = Presence { players: Some(9), invite: Some("https://elbmp.de/mitspielen#ab".into()), ..Default::default() }.activity();
        assert_eq!((&open["party"]["size"], &open["buttons"][0]["url"]), (&json!([4, 4]), &json!("https://elbmp.de/mitspielen#ab")));
    }
}
