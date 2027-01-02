//! Carries a round of EM4 from one hub to another, so nobody has to open a port. The game joins
//! "Direkt-IP" 127.0.0.1, where this listens; the host's hub hands everything on to its own game.
//! What the game calls into its network to fill the list "LAN" goes the same way.

use std::future::Future;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use iroh::endpoint::{Builder, Connection, RecvStream, SendStream, presets};
use iroh::{Endpoint, EndpointAddr, EndpointId, RelayMode, RelayUrl};
use serde_json::{Value, json};
use socket2::{Domain, Socket, Type};
use tokio::io::{AsyncReadExt, AsyncWriteExt, copy_bidirectional, join};
use tokio::net::{TcpListener, TcpSocket, TcpStream};
use tokio::sync::oneshot;
use tokio::task::JoinSet;
use tokio::time::{sleep, timeout};

/// EM4's own, `server_port` in its log. "Direkt-IP" takes no other.
const GAME_PORT: u16 = 58282;
/// Where a game that hosts answers those who look for one, over UDP.
const SEARCH_PORT: u16 = 12345;
const ALPN: &[u8] = b"em4-hub-tunnel/4";
const PATIENCE: Duration = Duration::from_secs(30);
/// Helps the hubs find each other and carries the round where they can't reach each other.
pub const RELAY: &str = "relay.elbmp.de";
/// The first byte of a stream.
const PLAY: u8 = 0;
const SEARCH: u8 = 1;
/// A hub before 2.16.13 doesn't know this one and just closes the stream.
const MOD: u8 = 2;
/// How often the player's hub asks, either side may switch its mod meanwhile.
const MOD_EVERY: Duration = Duration::from_secs(5);

/// The mod a hub would start the game with.
#[derive(Clone, Debug, PartialEq)]
pub struct Mod {
    pub id: String,
    pub name: String,
    /// None for a mod the hub didn't install.
    pub version: Option<String>,
}

pub type OwnMod = Arc<Mutex<Option<Mod>>>;

impl Mod {
    fn write(own: &OwnMod) -> Vec<u8> {
        let own = own.lock().unwrap();
        own.as_ref().map(|m| json!({ "id": m.id, "name": m.name, "version": m.version }).to_string().into_bytes()).unwrap_or_default()
    }

    /// From the other side, so it may hold anything.
    fn read(bytes: &[u8]) -> Option<Self> {
        let v: Value = serde_json::from_slice(bytes).ok()?;
        let text = |name: &str| Some(v[name].as_str()?.chars().filter(|c| !c.is_control()).take(40).collect::<String>()).filter(|t| !t.trim().is_empty());
        Some(Mod { id: text("id")?, name: text("name")?, version: text("version") })
    }
}

struct Link {
    line: Connection,
    theirs: OwnMod,
}

#[derive(Default)]
struct State {
    /// What the others enter; there once the host can be reached.
    code: Option<String>,
    links: Vec<Link>,
    /// Those who are playing, and the last to come.
    visits: Vec<Arc<Visit>>,
    ended: Option<String>,
}

pub struct Peer {
    /// Not through a relay. None while that isn't settled.
    pub direct: Option<bool>,
    pub delay: Duration,
    pub received: u64,
    pub sent: u64,
    /// None until it says so, and from an older hub.
    pub plays: Option<Mod>,
}

/// What the host's hub found when a player wanted to join. Goes to the player's hub as one byte.
#[derive(Clone, Copy, Debug, PartialEq)]
#[repr(u8)]
pub enum Found {
    Game,
    NotRunning,
    NotWaiting,
    Taken,
    Reserved,
    Refused,
    /// Nothing came from the host.
    Silence,
}

impl Found {
    pub const ALL: [Found; 7] =
        [Found::Game, Found::NotRunning, Found::NotWaiting, Found::Taken, Found::Reserved, Found::Refused, Found::Silence];

    fn read(byte: u8) -> Self {
        Self::ALL.into_iter().find(|f| *f as u8 == byte).unwrap_or(Found::Silence)
    }
}

/// The last time a player's game wanted to join, to see how far it came.
pub struct Visit {
    pub began: Instant,
    pub found: OnceLock<Found>,
    /// How long it lasted.
    pub over: OnceLock<Duration>,
}

impl Visit {
    fn begin(state: &Mutex<State>) -> Arc<Self> {
        let visit = Arc::new(Visit {
            began: Instant::now(),
            found: OnceLock::new(),
            over: OnceLock::new(),
        });
        let visits = &mut state.lock().unwrap().visits;
        visits.retain(|v| v.over.get().is_none());
        visits.push(visit.clone());
        visit
    }

    fn end(&self) {
        let _ = self.over.set(self.began.elapsed());
    }
}

/// Runs until it is dropped.
pub struct Tunnel {
    pub hosting: bool,
    state: Arc<Mutex<State>>,
    _stop: oneshot::Sender<()>,
}

impl Tunnel {
    /// Without our relay the public ones of iroh help out.
    pub fn host(own: OwnMod) -> Self {
        Self::run(true, || relay_answers().then(relay), async move |endpoint, relay, state| {
            let online = timeout(PATIENCE, endpoint.online()).await;
            online.map_err(|_| "Kein Vermittlungsserver erreichbar. Prüf deine Internetverbindung.")?;
            state.lock().unwrap().code = Some(code(endpoint.id(), relay.is_some()));
            serve(endpoint, game_here, (Ipv4Addr::LOCALHOST, SEARCH_PORT).into(), own, state).await;
            Ok(())
        })
    }

    pub fn join(code: &str, own: OwnMod) -> Result<Self, String> {
        let (host, relay) = read_code(code).ok_or("Das ist kein vollständiger Code. Kopier ihn beim Host noch einmal.")?;
        let to = relay.clone().into_iter().fold(EndpointAddr::new(host), EndpointAddr::with_relay_url);
        Ok(Self::run(false, || relay, async move |endpoint, _, state| {
            let door = TcpListener::bind((Ipv4Addr::LOCALHOST, GAME_PORT)).await;
            let door = door.map_err(|e| format!("Port {GAME_PORT} ist belegt. Hostet EM4 auf diesem Rechner gerade selbst? ({e})"))?;
            enter(endpoint, to, door, ears().await, own, state).await
        }))
    }

    fn run<F>(
        hosting: bool,
        relay: impl FnOnce() -> Option<RelayUrl> + Send + 'static,
        work: impl FnOnce(Endpoint, Option<RelayUrl>, Arc<Mutex<State>>) -> F + Send + 'static,
    ) -> Self
    where
        F: Future<Output = Result<(), String>>,
    {
        let state = Arc::<Mutex<State>>::default();
        let (stop, mut stopped) = oneshot::channel();
        let shared = state.clone();
        std::thread::spawn(move || {
            let relay = relay();
            let ended = match tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build() {
                Ok(runtime) => runtime.block_on(async {
                    let endpoint = builder(relay.as_ref()).bind().await.map_err(|e| format!("Netzwerk nicht verfügbar: {e}"))?;
                    let result = tokio::select! {
                        result = work(endpoint.clone(), relay, shared.clone()) => result,
                        _ = &mut stopped => Ok(()),
                    };
                    // Says goodbye, else the others wait for the timeout.
                    let _ = timeout(Duration::from_secs(3), endpoint.close()).await;
                    result
                }),
                Err(e) => Err(e.to_string()),
            };
            let mut state = shared.lock().unwrap();
            state.links.clear();
            state.ended = ended.err();
        });
        Tunnel { hosting, state, _stop: stop }
    }

    #[cfg(test)]
    pub fn pretend(hosting: bool, code: Option<&str>) -> Self {
        let state = State { code: code.map(Into::into), ..Default::default() };
        Tunnel { hosting, state: Arc::new(Mutex::new(state)), _stop: oneshot::channel().0 }
    }

    #[cfg(test)]
    pub fn pretend_visit(self, found: Found, over: bool) -> Self {
        let visit = Visit::begin(&self.state);
        visit.found.set(found).unwrap();
        if over {
            visit.end();
        }
        self
    }

    pub fn code(&self) -> Option<String> {
        self.state.lock().unwrap().code.clone()
    }

    /// The last one is the last to come.
    pub fn visits(&self) -> Vec<Arc<Visit>> {
        self.state.lock().unwrap().visits.clone()
    }

    /// Why it is over, if not because the player ended it.
    pub fn ended(&self) -> Option<String> {
        self.state.lock().unwrap().ended.clone()
    }

    pub fn peers(&self) -> Vec<Peer> {
        let mut state = self.state.lock().unwrap();
        state.links.retain(|link| link.line.close_reason().is_none());
        state.links.iter().map(peer).collect()
    }
}

fn peer(link: &Link) -> Peer {
    let stats = link.line.stats();
    let paths = link.line.paths();
    let path = paths.iter().find(|p| p.is_selected());
    Peer {
        direct: path.as_ref().map(|p| !p.is_relay()),
        delay: path.as_ref().map(|p| p.rtt()).unwrap_or_default(),
        received: stats.udp_rx.bytes,
        sent: stats.udp_tx.bytes,
        plays: link.theirs.lock().unwrap().clone(),
    }
}

/// With a relay of our own nobody else is asked, not even for the host's address: the code names the relay.
fn builder(relay: Option<&RelayUrl>) -> Builder {
    let builder = match relay {
        Some(url) => Endpoint::builder(presets::Minimal).relay_mode(RelayMode::custom([url.clone()])),
        None => Endpoint::builder(presets::N0),
    };
    builder.alpns(vec![ALPN.to_vec()])
}

fn relay() -> RelayUrl {
    format!("https://{RELAY}").parse().expect("a valid address")
}

fn relay_answers() -> bool {
    let http: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(5))).build().into();
    http.get(format!("https://{RELAY}/healthz")).call().is_ok()
}

fn code(host: EndpointId, our_relay: bool) -> String {
    if our_relay { format!("{host}@{RELAY}") } else { host.to_string() }
}

/// What stands in a code, or in a link with one. Another relay than ours is none: a stranger's link
/// must not send the hub to any server it likes.
fn read_code(text: &str) -> Option<(EndpointId, Option<RelayUrl>)> {
    let code = bare_code(text);
    match code.split_once('@') {
        Some((host, RELAY)) => Some((host.parse().ok()?, Some(relay()))),
        Some(_) => None,
        None => Some((code.parse().ok()?, None)),
    }
}

pub fn is_code(text: &str) -> bool {
    read_code(text).is_some()
}

/// A link carries its code at the end. Chats break lines and some encode the "@".
pub fn bare_code(text: &str) -> String {
    let text: String = text.split_whitespace().collect();
    text.trim_end_matches('/').rsplit(['#', '/']).next().unwrap_or_default().replace("%40", "@")
}

/// Who waits for connections on this machine: process and address.
fn listeners() -> Vec<(u32, SocketAddr)> {
    use windows_sys::Win32::NetworkManagement::IpHelper::{GetExtendedTcpTable, MIB_TCPROW_OWNER_PID, TCP_TABLE_OWNER_PID_LISTENER};
    const IPV4: u32 = 2;
    // Starts with the number of rows. Grows until the table fits, others open ports meanwhile.
    let mut table = vec![0u32; 1024];
    for _ in 0..5 {
        let mut size = (table.len() * 4) as u32;
        let result = unsafe { GetExtendedTcpTable(table.as_mut_ptr().cast(), &mut size, 0, IPV4, TCP_TABLE_OWNER_PID_LISTENER, 0) };
        if result == 0 {
            let rows = table[1..].chunks_exact(size_of::<MIB_TCPROW_OWNER_PID>() / 4).take(table[0] as usize);
            // State, local address and port, remote address and port, process; the numbers in network order.
            return rows.map(|r| (r[5], (Ipv4Addr::from(u32::from_be(r[1])), u16::from_be(r[2] as u16)).into())).collect();
        }
        table.resize(size as usize / 4 + 256, 0);
    }
    Vec::new()
}

fn game_here() -> Result<Vec<SocketAddr>, Found> {
    // Windows sets ranges of ports aside, for Hyper-V for example. Nobody can listen there.
    let reserved = || std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, GAME_PORT)).is_err_and(|e| e.raw_os_error() == Some(10013));
    find_game(&crate::adapter::game_pids().unwrap_or_default(), &listeners(), reserved)
}

fn find_game(games: &[u32], listeners: &[(u32, SocketAddr)], reserved: impl Fn() -> bool) -> Result<Vec<SocketAddr>, Found> {
    let here = |at: &SocketAddr| if at.ip().is_unspecified() { (Ipv4Addr::LOCALHOST, at.port()).into() } else { *at };
    let of_game = listeners.iter().filter(|(pid, _)| games.contains(pid)).map(|(_, at)| here(at));
    let of_port = listeners.iter().filter(|(_, at)| at.port() == GAME_PORT).map(|(_, at)| here(at));
    let (mut of_game, of_port): (Vec<_>, Vec<_>) = (of_game.collect(), of_port.collect());
    of_game.sort_by_key(|at| at.port() != GAME_PORT);
    match (games.is_empty(), of_game.is_empty(), of_port.is_empty()) {
        (_, false, _) => Ok(of_game),
        // A game under another name.
        (true, _, false) => Ok(of_port),
        (true, ..) => Err(Found::NotRunning),
        (_, _, false) => Err(Found::Taken),
        _ if reserved() => Err(Found::Reserved),
        _ => Err(Found::NotWaiting),
    }
}

async fn serve<F>(endpoint: Endpoint, game: F, search: SocketAddr, own: OwnMod, state: Arc<Mutex<State>>)
where
    F: Fn() -> Result<Vec<SocketAddr>, Found> + Clone + Send + 'static,
{
    let mut last = 1;
    while let Some(incoming) = endpoint.accept().await {
        // An address of their own per player, in case the game tells them apart by it.
        last = if last == 254 { 2 } else { last + 1 };
        let from = Ipv4Addr::new(127, 0, 0, last);
        let (game, own, state) = (game.clone(), own.clone(), state.clone());
        tokio::spawn(async move {
            let Ok(link) = incoming.await else { return };
            let theirs = OwnMod::default();
            state.lock().unwrap().links.push(Link { line: link.clone(), theirs: theirs.clone() });
            while let Ok((mut send, mut recv)) = link.accept_bi().await {
                let (game, own, theirs, state) = (game.clone(), own.clone(), theirs.clone(), state.clone());
                tokio::spawn(async move {
                    match recv.read_u8().await {
                        Ok(PLAY) => {
                            let visit = Visit::begin(&state);
                            let game = match game() {
                                Ok(at) => reach(&at, from).await.ok_or(Found::Refused),
                                Err(found) => Err(found),
                            };
                            let found = game.as_ref().err().copied().unwrap_or(Found::Game);
                            let _ = visit.found.set(found);
                            if send.write_u8(found as u8).await.is_ok()
                                && let Ok(game) = game
                            {
                                pump(game, send, recv).await;
                            }
                            visit.end();
                        }
                        Ok(SEARCH) => _ = timeout(PATIENCE, answer(search, send, recv)).await,
                        Ok(MOD) => _ = timeout(PATIENCE, swap(&own, &theirs, send, recv)).await,
                        _ => {}
                    }
                });
            }
        });
    }
}

async fn reach(games: &[SocketAddr], from: Ipv4Addr) -> Option<TcpStream> {
    for game in games {
        // Without the address of its own as well, in case something on this machine minds it.
        for from in [Some(from).filter(|_| game.ip().is_loopback()), None] {
            let socket = TcpSocket::new_v4().ok()?;
            if from.is_some_and(|from| socket.bind((from, 0).into()).is_err()) {
                continue;
            }
            if let Ok(Ok(stream)) = timeout(Duration::from_secs(3), socket.connect(*game)).await {
                return Some(stream);
            }
        }
    }
    None
}

/// A number, the length and the text. The game takes only an answer with the number of its last call.
fn is_call(packet: &[u8]) -> bool {
    packet.len() == 12 && packet[2..] == *b"\x00\x08game=EM4"
}

async fn answer(game: SocketAddr, mut send: SendStream, mut recv: RecvStream) -> Option<()> {
    let call = recv.read_to_end(64).await.ok().filter(|call| is_call(call))?;
    let socket = tokio::net::UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).await.ok()?;
    socket.connect(game).await.ok()?;
    socket.send(&call).await.ok()?;
    let mut answer = [0; 2048];
    let len = timeout(Duration::from_secs(2), socket.recv(&mut answer)).await.ok()?.ok()?;
    send.write_all(&answer[..len]).await.ok()?;
    send.finish().ok()
}

/// The addresses of this machine in its networks, a VPN's too.
async fn addresses() -> Vec<Ipv4Addr> {
    let own = tokio::net::lookup_host(("", 0)).await.into_iter().flatten();
    own.filter_map(|at| if let IpAddr::V4(ip) = at.ip() { Some(ip) } else { None }).filter(|ip| !ip.is_loopback()).collect()
}

/// Hears what the game on this machine calls into the network. It shares the port, but on all addresses
/// at once the answer to 127.0.0.1 could end up here instead of in the game.
/// shortcut: a network that comes up later stays unheard, look again when players miss the list.
async fn ears() -> Vec<tokio::net::UdpSocket> {
    let ear = |ip| {
        let socket = Socket::new(Domain::IPV4, Type::DGRAM, None)?;
        socket.set_reuse_address(true)?;
        socket.set_nonblocking(true)?;
        socket.bind(&SocketAddr::from((ip, SEARCH_PORT)).into())?;
        tokio::net::UdpSocket::from_std(socket.into())
    };
    addresses().await.into_iter().filter_map(|ip| ear(ip).ok()).collect()
}

/// Passes the game's calls to the host and its answers back, so the round shows up in the list "LAN".
/// The game then joins where the answer came from: 127.0.0.1.
async fn show(link: Connection, ear: tokio::net::UdpSocket) {
    let Ok(mouth) = tokio::net::UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).await else { return };
    let own = ear.local_addr().map(|at| at.ip()).ok();
    let mut call = [0; 64];
    loop {
        let Ok((len, from)) = ear.recv_from(&mut call).await else {
            sleep(Duration::from_secs(1)).await;
            continue;
        };
        if !is_call(&call[..len]) || Some(from.ip()) != own {
            continue;
        }
        let ask = async {
            let (mut send, mut recv) = link.open_bi().await.ok()?;
            send.write_all(&[SEARCH]).await.ok()?;
            send.write_all(&call[..len]).await.ok()?;
            send.finish().ok()?;
            recv.read_to_end(2048).await.ok().filter(|answer| !answer.is_empty())
        };
        if let Ok(Some(answer)) = timeout(Duration::from_secs(5), ask).await {
            let _ = mouth.send_to(&answer, (Ipv4Addr::LOCALHOST, from.port())).await;
        }
    }
}

/// Takes the other side's mod and tells it the own.
async fn swap(own: &OwnMod, theirs: &OwnMod, mut send: SendStream, mut recv: RecvStream) -> Option<()> {
    send.write_all(&Mod::write(own)).await.ok()?;
    send.finish().ok()?;
    let said = recv.read_to_end(1024).await.ok()?;
    *theirs.lock().unwrap() = Mod::read(&said);
    Some(())
}

async fn compare(link: Connection, own: OwnMod, theirs: OwnMod) {
    loop {
        let ask = async {
            let (mut send, recv) = link.open_bi().await.ok()?;
            send.write_u8(MOD).await.ok()?;
            swap(&own, &theirs, send, recv).await
        };
        let _ = timeout(MOD_EVERY, ask).await;
        sleep(MOD_EVERY).await;
    }
}

async fn enter(
    endpoint: Endpoint,
    to: EndpointAddr,
    door: TcpListener,
    ears: Vec<tokio::net::UdpSocket>,
    own: OwnMod,
    state: Arc<Mutex<State>>,
) -> Result<(), String> {
    let link = timeout(PATIENCE, endpoint.connect(to, ALPN)).await;
    let link = link.ok().and_then(Result::ok).ok_or("Der Host ist nicht erreichbar. Läuft die Sitzung in seinem Companion noch?")?;
    let theirs = OwnMod::default();
    state.lock().unwrap().links.push(Link { line: link.clone(), theirs: theirs.clone() });
    // They end when this is dropped.
    let mut beside = JoinSet::new();
    beside.spawn(compare(link.clone(), own, theirs));
    for ear in ears {
        beside.spawn(show(link.clone(), ear));
    }
    loop {
        tokio::select! {
            _ = link.closed() => return Err("Die Verbindung zum Host ist beendet.".into()),
            game = door.accept() => {
                let Ok((game, _)) = game else { continue };
                let (link, visit) = (link.clone(), Visit::begin(&state));
                tokio::spawn(async move {
                    let stream = async {
                        let (mut send, mut recv) = link.open_bi().await.ok()?;
                        // The host learns of a stream only with its first byte, and the game may wait for the host's.
                        send.write_u8(PLAY).await.ok()?;
                        let found = Found::read(recv.read_u8().await.ok()?);
                        Some((found, send, recv))
                    };
                    let stream = timeout(PATIENCE, stream).await.ok().flatten();
                    let _ = visit.found.set(stream.as_ref().map_or(Found::Silence, |(found, ..)| *found));
                    if let Some((Found::Game, send, recv)) = stream {
                        pump(game, send, recv).await;
                    }
                    visit.end();
                });
            }
        }
    }
}

async fn pump(mut game: TcpStream, send: SendStream, recv: RecvStream) {
    let _ = game.set_nodelay(true);
    let _ = copy_bidirectional(&mut game, &mut join(recv, send)).await;
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Speaks first, as a game may, then sends everything back.
    async fn game() -> SocketAddr {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let at = listener.local_addr().unwrap();
        tokio::spawn(async move {
            while let Ok((mut player, from)) = listener.accept().await {
                tokio::spawn(async move {
                    let IpAddr::V4(ip) = from.ip() else { unreachable!() };
                    player.write_all(&ip.octets()).await.unwrap();
                    let (mut r, mut w) = player.split();
                    tokio::io::copy(&mut r, &mut w).await
                });
            }
        });
        at
    }

    fn here(games: Vec<SocketAddr>) -> impl Fn() -> Result<Vec<SocketAddr>, Found> + Clone {
        move || Ok(games.clone())
    }

    fn plays(version: &str) -> OwnMod {
        Arc::new(Mutex::new(Some(Mod { id: "ELBMP".into(), name: "Elbstadt".into(), version: Some(version.into()) })))
    }

    #[test]
    fn the_other_sides_mod_is_read_with_care() {
        let own = plays("0.7.2");
        assert_eq!(Mod::read(&Mod::write(&own)), *own.lock().unwrap());
        assert!(Mod::write(&OwnMod::default()).is_empty());
        for broken in [&b""[..], b"{}", br#"{"id":"x"}"#, br#"{"id":"x","name":" "}"#, b"\xff"] {
            assert_eq!(Mod::read(broken), None);
        }
        let long = json!({ "id": "x", "name": format!("a\n{}", "b".repeat(500)), "version": 7 }).to_string();
        let read = Mod::read(long.as_bytes()).unwrap();
        assert!(read.name.len() == 40 && !read.name.contains('\n') && read.version.is_none());
    }

    /// Only on this machine: no relay, no lookup, no firewall prompt.
    async fn local() -> Endpoint {
        let builder = Endpoint::builder(presets::Minimal).relay_mode(RelayMode::Disabled).alpns(vec![ALPN.to_vec()]);
        builder.clear_ip_transports().bind_addr((Ipv4Addr::LOCALHOST, 0)).unwrap().bind().await.unwrap()
    }

    /// The address the game's player types, and the joining hub's state.
    async fn joined(endpoint: Endpoint, to: EndpointAddr, own: OwnMod) -> (SocketAddr, Arc<Mutex<State>>) {
        let door = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let (at, state) = (door.local_addr().unwrap(), Arc::<Mutex<State>>::default());
        let shared = state.clone();
        tokio::spawn(async move {
            let ended = enter(endpoint, to, door, Vec::new(), own, shared.clone()).await.err();
            shared.lock().unwrap().ended = ended;
        });
        (at, state)
    }

    /// Plays a little and returns the address the game saw.
    async fn play(at: SocketAddr) -> [u8; 4] {
        let mut game = TcpStream::connect(at).await.unwrap();
        let mut seen = [0; 4];
        timeout(PATIENCE, game.read_exact(&mut seen)).await.expect("the game's greeting").unwrap();
        let sent: Vec<u8> = (0..200_000u32).map(|i| i as u8).collect();
        let (mut r, mut w) = game.split();
        let mut back = Vec::new();
        let send = async {
            w.write_all(&sent).await.unwrap();
            w.shutdown().await.unwrap();
        };
        let (_, read) = tokio::join!(send, timeout(PATIENCE, r.read_to_end(&mut back)));
        read.expect("the end").unwrap();
        assert!(back == sent);
        seen
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn players_reach_the_hosts_game_and_hear_when_it_is_over() {
        let (host, state) = (local().await, Arc::<Mutex<State>>::default());
        let to = EndpointAddr::new(host.id()).with_ip_addr(host.bound_sockets()[0]);
        // The first address answers nobody, as when the game listens only on its network's.
        let nobody = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap().local_addr().unwrap();
        tokio::spawn(serve(host.clone(), here(vec![nobody, game().await]), nobody, plays("0.7.2"), state.clone()));

        let a_mod = plays("0.7.1");
        let (a, a_state) = joined(local().await, to.clone(), a_mod.clone()).await;
        let (b, _) = joined(local().await, to, OwnMod::default()).await;
        let (a_ip, b_ip) = tokio::join!(play(a), play(b));
        assert_ne!(a_ip, b_ip, "the game can tell the players apart");
        assert_eq!(play(a).await, a_ip, "and knows them again");
        let peers: Vec<Peer> = state.lock().unwrap().links.iter().map(peer).collect();
        assert_eq!(peers.len(), 2);
        assert!(peers.iter().all(|p| p.direct == Some(true) && p.received > 200_000 && p.sent > 200_000));
        for state in [&state, &a_state] {
            let visit = state.lock().unwrap().visits.last().unwrap().clone();
            timeout(PATIENCE, async {
                while visit.over.get().is_none() {
                    sleep(Duration::from_millis(20)).await;
                }
            })
            .await
            .expect("the visit's end");
            assert_eq!(visit.found.get(), Some(&Found::Game));
        }

        let said = async |state: &Mutex<State>, want: &str| {
            let heard = || state.lock().unwrap().links.iter().any(|l| peer(l).plays.and_then(|m| m.version).as_deref() == Some(want));
            timeout(PATIENCE, async {
                while !heard() {
                    sleep(Duration::from_millis(20)).await;
                }
            })
            .await
            .unwrap_or_else(|_| panic!("{want} never came"));
        };
        said(&state, "0.7.1").await;
        said(&a_state, "0.7.2").await;
        a_mod.lock().unwrap().as_mut().unwrap().version = Some("0.7.2".into());
        said(&state, "0.7.2").await;

        host.close().await;
        timeout(PATIENCE, async {
            while a_state.lock().unwrap().ended.is_none() {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .expect("the player's hub notices");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn without_a_game_both_are_told() {
        let (host, state) = (local().await, Arc::<Mutex<State>>::default());
        let to = EndpointAddr::new(host.id()).with_ip_addr(host.bound_sockets()[0]);
        let nobody = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap().local_addr().unwrap();
        tokio::spawn(serve(host, || Err(Found::Reserved), nobody, OwnMod::default(), state.clone()));
        let (at, player) = joined(local().await, to, OwnMod::default()).await;
        let mut game = TcpStream::connect(at).await.unwrap();
        let read = timeout(PATIENCE, game.read(&mut [0; 4])).await.expect("the door closes again");
        assert!(matches!(read, Ok(0) | Err(_)));
        for state in [state, player] {
            assert_eq!(state.lock().unwrap().visits.last().unwrap().found.get(), Some(&Found::Reserved));
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_search_finds_the_hosts_game() {
        let udp = async || tokio::net::UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let (hosting, ear, searching) = (udp().await, udp().await, udp().await);
        let (search, heard_at) = (hosting.local_addr().unwrap(), ear.local_addr().unwrap());
        tokio::spawn(async move {
            let mut call = [0; 64];
            while let Ok((len, from)) = hosting.recv_from(&mut call).await {
                assert!(is_call(&call[..len]), "nothing else reaches the game");
                hosting.send_to(&[&call[..2], b"\x80\x0eserver_name=EM"].concat(), from).await.unwrap();
            }
        });
        let host = local().await;
        let to = EndpointAddr::new(host.id()).with_ip_addr(host.bound_sockets()[0]);
        tokio::spawn(serve(host, here(Vec::new()), search, OwnMod::default(), Arc::default()));
        let player = local().await;
        let link = player.connect(to, ALPN).await.unwrap();

        // Around the player's hub, as a stranger might.
        let (mut send, mut recv) = link.open_bi().await.unwrap();
        send.write_all(b"\x01something else").await.unwrap();
        send.finish().unwrap();
        assert!(recv.read_to_end(64).await.unwrap().is_empty());

        tokio::spawn(show(link, ear));
        for number in [b"\x44\xf5", b"\x4f\x64"] {
            searching.send_to(b"something else", heard_at).await.unwrap();
            searching.send_to(&[number, &b"\x00\x08game=EM4"[..]].concat(), heard_at).await.unwrap();
            let mut answer = [0; 64];
            let (len, from) = timeout(PATIENCE, searching.recv_from(&mut answer)).await.expect("an answer").unwrap();
            assert_eq!(answer[..len], [number, &b"\x80\x0eserver_name=EM"[..]].concat());
            assert_eq!(from.ip(), Ipv4Addr::LOCALHOST, "where the game then joins");
        }
    }

    #[test]
    fn the_game_is_found_where_it_waits() {
        let at = |text: &str| text.parse::<SocketAddr>().unwrap();
        let (free, reserved) = (|| false, || true);
        let (game, other) = (7, 8);
        let everywhere = [(other, at("0.0.0.0:80")), (game, at("0.0.0.0:58282"))];
        assert_eq!(find_game(&[game], &everywhere, free), Ok(vec![at("127.0.0.1:58282")]));
        let elsewhere = [(other, at("127.0.0.1:58282")), (game, at("192.0.2.7:58283")), (game, at("192.0.2.7:58282"))];
        assert_eq!(find_game(&[game], &elsewhere, free), Ok(vec![at("192.0.2.7:58282"), at("192.0.2.7:58283")]));
        assert_eq!(find_game(&[], &everywhere, free), Ok(vec![at("127.0.0.1:58282")]), "renamed");
        assert_eq!(find_game(&[], &everywhere[..1], free), Err(Found::NotRunning));
        assert_eq!(find_game(&[game], &elsewhere[..1], free), Err(Found::Taken));
        assert_eq!(find_game(&[game], &everywhere[..1], reserved), Err(Found::Reserved));
        assert_eq!(find_game(&[game], &everywhere[..1], free), Err(Found::NotWaiting));

        let waiting = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        assert!(listeners().contains(&(std::process::id(), waiting.local_addr().unwrap())));
        assert!(Found::ALL.into_iter().all(|found| Found::read(found as u8) == found));
    }

    #[test]
    fn a_code_names_the_host_and_its_relay() {
        let host = iroh::SecretKey::generate().public();
        let (public, ours) = (code(host, false), code(host, true));
        assert_eq!(read_code(&public), Some((host, None)));
        assert_eq!(ours, format!("{host}@relay.elbmp.de"));
        let broken = ours.replace("relay.", " relay.\n");
        for text in [&ours, &format!("https://elbmp.de/mitspielen#{ours}"), &format!("em4hub://mitspielen/{}/", ours.replace('@', "%40")), &broken] {
            assert_eq!(read_code(text), Some((host, Some(relay()))), "{text}");
            assert_eq!(bare_code(text), ours);
        }
        for wrong in ["", "abc", "https://elbmp.de/mitspielen", &public[..60], &format!("{host}@"), &format!("{host}@relay.example.org"), "@relay.elbmp.de"] {
            assert!(!is_code(wrong), "{wrong}");
        }
    }

    /// `EM4_RELAY=http://127.0.0.1:3340 cargo test relay -- --ignored`, or `public`. Everything
    /// goes through the relay, so no port opens and Windows doesn't ask.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    #[ignore = "needs a relay"]
    async fn a_round_goes_through_a_relay() {
        let relay = std::env::var("EM4_RELAY").ok().filter(|r| r != "public").map(|r| r.parse::<RelayUrl>().unwrap());
        let bind = || builder(relay.as_ref()).clear_ip_transports().bind();
        let host = bind().await.unwrap();
        timeout(PATIENCE, host.online()).await.expect("a relay");
        let id = host.id();
        let state = Arc::<Mutex<State>>::default();
        let game_at = game().await;
        tokio::spawn(serve(host, here(vec![game_at]), game_at, OwnMod::default(), state.clone()));
        let to = relay.clone().into_iter().fold(EndpointAddr::new(id), EndpointAddr::with_relay_url);
        let (at, _) = joined(bind().await.unwrap(), to, OwnMod::default()).await;
        play(at).await;
        let peers: Vec<Peer> = state.lock().unwrap().links.iter().map(peer).collect();
        assert_eq!(peers[0].direct, Some(false));

        let mut game = TcpStream::connect(at).await.unwrap();
        game.set_nodelay(true).unwrap();
        game.read_exact(&mut [0; 4]).await.unwrap();
        let mut trips = Vec::new();
        for _ in 0..40 {
            tokio::time::sleep(Duration::from_millis(50)).await;
            let start = std::time::Instant::now();
            game.write_all(&[7; 200]).await.unwrap();
            game.read_exact(&mut [0; 200]).await.unwrap();
            trips.push(start.elapsed());
        }
        trips.sort();
        println!("Umlauf über das Relay: Mitte {:?}, längster {:?}", trips[20], trips[39]);
    }
}
