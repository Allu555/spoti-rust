//! Headless harness for the whole pipeline: `bccli search <q>`, `bccli play <q> [secs]`.
use std::sync::atomic::AtomicU64;
use std::time::{Duration, Instant};
#[path = "../secure.rs"]
mod secure;
use ytm::{Client, SearchFilter};

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let cmd = args.first().map(|s| s.as_str()).unwrap_or("help");
    let yt = Client::new()?;
    match cmd {
        "search" => {
            for shelf in yt.search(&args[1..].join(" "), SearchFilter::All)? {
                println!("== {}", shelf.title);
                for i in shelf.items.iter().take(5) {
                    println!("  [{:?}] {} — {} ({})", i.kind, i.title, i.subtitle, i.id);
                }
            }
        }
        "video" => {
            // bccli video <title> <artist>
            println!("{:?}", yt.music_video(&args[1], &args[2])?);
        }
        "probe-web" => {
            yt.set_auth(secure::load()?);
            println!("signed_in={}", yt.is_signed_in());
            println!("{}", yt.probe_web_player(&args[1])?);
        }
        "home" => {
            let h = yt.home()?;
            for s in &h.shelves {
                println!("== {} ({})", s.title, s.items.len());
            }
            if let Some(t) = &h.continuation {
                let more = yt.home_more(t)?;
                println!("-- continuation: {} more shelves, next token: {}", more.shelves.len(), more.continuation.is_some());
                for s in &more.shelves {
                    println!("== {} ({})", s.title, s.items.len());
                }
            }
        }
        "lyrics" => {
            let l = yt.lyrics(&args[1], &args[2], None, args.get(3).and_then(|d| d.parse().ok()))?;
            match l {
                Some(l) => println!("{} synced lines, {} plain chars; first: {:?}", l.synced.len(), l.plain.len(), l.synced.first()),
                None => println!("no lyrics"),
            }
        }
        "play" => {
            let secs: u64 = args.last().and_then(|s| s.parse().ok()).unwrap_or(20);
            let q = args[1..args.len() - if args.last().and_then(|s| s.parse::<u64>().ok()).is_some() { 1 } else { 0 }].join(" ");
            let song = if let Some(id) = q.strip_prefix("id:") {
                ytm::Item { id: id.to_string(), title: id.to_string(), ..Default::default() }
            } else {
                yt.search(&q, SearchFilter::Songs)?
                    .into_iter()
                    .flat_map(|s| s.items)
                    .next()
                    .ok_or_else(|| anyhow::anyhow!("no results"))?
            };
            println!("playing {} — {} ({})", song.title, song.subtitle, song.id);
            let progress = AtomicU64::new(0);
            let t0 = Instant::now();
            let (info, bytes) = yt.fetch_audio(&song.id, Some(&progress))?;
            println!("  {} itag {} {} kbps, {} bytes in {:.1}s", info.client, info.itag, info.bitrate / 1000, bytes.len(), t0.elapsed().as_secs_f32());
            let player = audio::Player::new()?;
            player.load(std::sync::Arc::new(bytes), 0.0, true);
            let start = Instant::now();
            let mut seeked = false;
            while start.elapsed() < Duration::from_secs(secs) {
                std::thread::sleep(Duration::from_millis(1000));
                println!("  {:?} pos {:.1}/{:.1}", player.state(), player.position(), player.duration());
                if !seeked && start.elapsed().as_secs() >= 3 {
                    seeked = true;
                    let target = (player.duration() * 0.6).max(30.0);
                    println!("  -> seek to {target:.0}s");
                    player.seek(target);
                }
                if let Some(e) = player.take_error() {
                    anyhow::bail!("player error: {e}");
                }
            }
        }
        _ => println!("usage: bccli search <q> | home | lyrics <title> <artist> [secs] | play <q> [seconds]"),
    }
    Ok(())
}
