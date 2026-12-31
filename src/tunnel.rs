//! Carries a round of EM4 from one hub to another, so nobody has to open a port. The game joins
//! "Direkt-IP" 127.0.0.1, where this listens; the host's hub hands everything on to its own game.

use std::future::Future;
use std::io;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use iroh::endpoint::{Builder, Connection, RecvStream, SendStream, presets};
use iroh::{Endpoint, EndpointAddr, EndpointId, RelayMode, RelayUrl};
use tokio::io::{AsyncReadExt, AsyncWriteExt, copy_bidirectional, join};
use tokio::net::{TcpListener, TcpSocket, TcpStream};
use tokio::sync::oneshot;
use tokio::time::timeout;

/// EM4's own, `server_port` in its log. "Direkt-IP" takes no other.
const GAME_PORT: u16 = 58282;
const ALPN: &[u8] = b"em4-hub-tunnel/1";
const PATIENCE: Duration = Duration::from_secs(30);

#[derive(Default)]
struct State {
    /// What the others enter; there once the host can be reached.
    code: Option<String>,
    links: Vec<Connection>,
    /// The last player to come found no game on this machine.
    no_game: bool,
    ended: Option<String>,
}

pub struct Peer {
    /// Not through a relay. None while that isn't settled.
    pub direct: Option<bool>,
    pub delay: Duration,
    pub bytes: u64,
}

/// Runs until it is dropped.
pub struct Tunnel {
    pub hosting: bool,
    state: Arc<Mutex<State>>,
    _stop: oneshot::Sender<()>,
}

impl Tunnel {
    /// `relay` is a server of our own, without one the public relays of iroh help out.
    pub fn host(relay: Option<RelayUrl>) -> Self {
        Self::run(true, builder(relay.as_ref()), async move |endpoint, state| {
            let online = timeout(PATIENCE, endpoint.online()).await;
            online.map_err(|_| "Kein Vermittlungsserver erreichbar. Prüf deine Internetverbindung und das Relay.")?;
            state.lock().unwrap().code = Some(code(endpoint.id(), relay.as_ref()));
            serve(endpoint, games(), state).await;
            Ok(())
        })
    }

    pub fn join(code: &str) -> Result<Self, String> {
        let (host, relay) = read_code(code).ok_or("Das ist kein vollständiger Code. Kopier ihn beim Host noch einmal.")?;
        let builder = builder(relay.as_ref());
        let to = relay.into_iter().fold(EndpointAddr::new(host), EndpointAddr::with_relay_url);
        Ok(Self::run(false, builder, async move |endpoint, state| {
            let door = TcpListener::bind((Ipv4Addr::LOCALHOST, GAME_PORT)).await;
            let door = door.map_err(|e| format!("Port {GAME_PORT} ist belegt. Hostet EM4 auf diesem Rechner gerade selbst? ({e})"))?;
            enter(endpoint, to, door, state).await
        }))
    }

    fn run<F>(hosting: bool, builder: Builder, work: impl FnOnce(Endpoint, Arc<Mutex<State>>) -> F + Send + 'static) -> Self
    where
        F: Future<Output = Result<(), String>>,
    {
        let state = Arc::<Mutex<State>>::default();
        let (stop, mut stopped) = oneshot::channel();
        let shared = state.clone();
        std::thread::spawn(move || {
            let ended = match tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build() {
                Ok(runtime) => runtime.block_on(async {
                    let endpoint = builder.bind().await.map_err(|e| format!("Netzwerk nicht verfügbar: {e}"))?;
                    let result = tokio::select! {
                        result = work(endpoint.clone(), shared.clone()) => result,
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

    pub fn code(&self) -> Option<String> {
        self.state.lock().unwrap().code.clone()
    }

    pub fn no_game(&self) -> bool {
        self.state.lock().unwrap().no_game
    }

    /// Why it is over, if not because the player ended it.
    pub fn ended(&self) -> Option<String> {
        self.state.lock().unwrap().ended.clone()
    }

    pub fn peers(&self) -> Vec<Peer> {
        let mut state = self.state.lock().unwrap();
        state.links.retain(|link| link.close_reason().is_none());
        state.links.iter().map(peer).collect()
    }
}

fn peer(link: &Connection) -> Peer {
    let stats = link.stats();
    let paths = link.paths();
    let path = paths.iter().find(|p| p.is_selected());
    Peer {
        direct: path.as_ref().map(|p| !p.is_relay()),
        delay: path.as_ref().map(|p| p.rtt()).unwrap_or_default(),
        bytes: stats.udp_tx.bytes + stats.udp_rx.bytes,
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

/// "relay.example.org" or a whole address.
pub fn read_relay(text: &str) -> Option<RelayUrl> {
    let text = text.trim().trim_end_matches('/');
    let url = if text.contains("://") { text.to_string() } else { format!("https://{text}") };
    url.parse().ok().filter(|_| !text.is_empty())
}

fn code(host: EndpointId, relay: Option<&RelayUrl>) -> String {
    let Some(relay) = relay else { return host.to_string() };
    let relay = relay.to_string();
    let relay = relay.strip_prefix("https://").unwrap_or(&relay);
    format!("{host}@{}", relay.trim_end_matches(['/', '.']))
}

fn read_code(code: &str) -> Option<(EndpointId, Option<RelayUrl>)> {
    let code: String = code.split_whitespace().collect();
    match code.split_once('@') {
        Some((host, relay)) => Some((host.parse().ok()?, Some(read_relay(relay)?))),
        None => Some((code.parse().ok()?, None)),
    }
}

/// Where the game on this machine may listen: everywhere, or only on the address of its network.
fn games() -> Vec<SocketAddr> {
    let network = || {
        // Sends nothing, but tells which address would be used.
        let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
        socket.connect((Ipv4Addr::new(192, 0, 2, 1), 9)).ok()?;
        Some(socket.local_addr().ok()?.ip())
    };
    [Some(IpAddr::from(Ipv4Addr::LOCALHOST)), network()].into_iter().flatten().map(|ip| (ip, GAME_PORT).into()).collect()
}

async fn serve(endpoint: Endpoint, games: Vec<SocketAddr>, state: Arc<Mutex<State>>) {
    let mut last = 1;
    while let Some(incoming) = endpoint.accept().await {
        // An address of their own per player, in case the game tells them apart by it.
        last = if last == 254 { 2 } else { last + 1 };
        let from = Ipv4Addr::new(127, 0, 0, last);
        let (games, state) = (games.clone(), state.clone());
        tokio::spawn(async move {
            let Ok(link) = incoming.await else { return };
            state.lock().unwrap().links.push(link.clone());
            while let Ok((send, mut recv)) = link.accept_bi().await {
                let (games, state) = (games.clone(), state.clone());
                tokio::spawn(async move {
                    if recv.read_u8().await.is_err() {
                        return;
                    }
                    let game = reach(&games, from).await;
                    state.lock().unwrap().no_game = game.is_err();
                    if let Ok(game) = game {
                        pump(game, send, recv).await;
                    }
                });
            }
        });
    }
}

async fn reach(games: &[SocketAddr], from: Ipv4Addr) -> io::Result<TcpStream> {
    let mut result = Err(io::ErrorKind::NotFound.into());
    for game in games {
        let socket = TcpSocket::new_v4()?;
        if game.ip().is_loopback() {
            socket.bind((from, 0).into())?;
        }
        result = socket.connect(*game).await;
        if result.is_ok() {
            break;
        }
    }
    result
}

async fn enter(endpoint: Endpoint, to: EndpointAddr, door: TcpListener, state: Arc<Mutex<State>>) -> Result<(), String> {
    let link = timeout(PATIENCE, endpoint.connect(to, ALPN)).await;
    let link = link.ok().and_then(Result::ok).ok_or("Der Host ist nicht erreichbar. Läuft die Sitzung in seinem Hub noch?")?;
    state.lock().unwrap().links.push(link.clone());
    loop {
        tokio::select! {
            _ = link.closed() => return Err("Die Verbindung zum Host ist beendet.".into()),
            game = door.accept() => {
                let Ok((game, _)) = game else { continue };
                let link = link.clone();
                tokio::spawn(async move {
                    let Ok((mut send, recv)) = link.open_bi().await else { return };
                    // The host learns of a stream only with its first byte, and the game may wait for the host's.
                    if send.write_u8(0).await.is_ok() {
                        pump(game, send, recv).await;
                    }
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

    /// Only on this machine: no relay, no lookup, no firewall prompt.
    async fn local() -> Endpoint {
        let builder = Endpoint::builder(presets::Minimal).relay_mode(RelayMode::Disabled).alpns(vec![ALPN.to_vec()]);
        builder.clear_ip_transports().bind_addr((Ipv4Addr::LOCALHOST, 0)).unwrap().bind().await.unwrap()
    }

    /// The address the game's player types, and the joining hub's state.
    async fn joined(endpoint: Endpoint, to: EndpointAddr) -> (SocketAddr, Arc<Mutex<State>>) {
        let door = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let (at, state) = (door.local_addr().unwrap(), Arc::<Mutex<State>>::default());
        let shared = state.clone();
        tokio::spawn(async move {
            let ended = enter(endpoint, to, door, shared.clone()).await.err();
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
        tokio::spawn(serve(host.clone(), vec![nobody, game().await], state.clone()));

        let (a, a_state) = joined(local().await, to.clone()).await;
        let (b, _) = joined(local().await, to).await;
        let (a_ip, b_ip) = tokio::join!(play(a), play(b));
        assert_ne!(a_ip, b_ip, "the game can tell the players apart");
        assert_eq!(play(a).await, a_ip, "and knows them again");
        let peers: Vec<Peer> = state.lock().unwrap().links.iter().map(peer).collect();
        assert_eq!(peers.len(), 2);
        assert!(peers.iter().all(|p| p.direct == Some(true) && p.bytes > 200_000));
        assert!(!state.lock().unwrap().no_game);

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
    async fn without_a_game_the_host_is_told() {
        let (host, state) = (local().await, Arc::<Mutex<State>>::default());
        let to = EndpointAddr::new(host.id()).with_ip_addr(host.bound_sockets()[0]);
        let nobody = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap().local_addr().unwrap();
        tokio::spawn(serve(host, vec![nobody], state.clone()));
        let (at, _) = joined(local().await, to).await;
        let mut game = TcpStream::connect(at).await.unwrap();
        let read = timeout(PATIENCE, game.read(&mut [0; 4])).await.expect("the door closes again");
        assert!(matches!(read, Ok(0) | Err(_)));
        assert!(state.lock().unwrap().no_game);
    }

    #[test]
    fn a_code_names_the_host_and_its_relay() {
        let host = iroh::SecretKey::generate().public();
        let relay = read_relay(" relay.example.org/ ").unwrap();
        assert_eq!(read_code(&code(host, None)), Some((host, None)));
        assert_eq!(code(host, Some(&relay)), format!("{host}@relay.example.org"));
        assert_eq!(read_code(&format!(" {host}@relay.\nexample.org ")), Some((host, Some(relay))), "broken by a chat");
        let local = read_relay("http://127.0.0.1:3340").unwrap();
        assert_eq!(read_code(&code(host, Some(&local))), Some((host, Some(local))));
        for wrong in ["", "abc", &host.to_string()[..60], &format!("{host}@"), "@relay.example.org"] {
            assert_eq!(read_code(wrong), None, "{wrong}");
        }
        assert_eq!(read_relay("  "), None);
    }

    /// `EM4_RELAY=http://127.0.0.1:3340 cargo test relay -- --ignored`, or `public`. Everything
    /// goes through the relay, so no port opens and Windows doesn't ask.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    #[ignore = "needs a relay"]
    async fn a_round_goes_through_a_relay() {
        let relay = read_relay(&std::env::var("EM4_RELAY").unwrap()).filter(|r| r.host_str() != Some("public"));
        let bind = || builder(relay.as_ref()).clear_ip_transports().bind();
        let host = bind().await.unwrap();
        timeout(PATIENCE, host.online()).await.expect("a relay");
        let (id, relay) = read_code(&code(host.id(), relay.as_ref())).unwrap();
        let state = Arc::<Mutex<State>>::default();
        tokio::spawn(serve(host, vec![game().await], state.clone()));
        let to = relay.into_iter().fold(EndpointAddr::new(id), EndpointAddr::with_relay_url);
        let (at, _) = joined(bind().await.unwrap(), to).await;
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
