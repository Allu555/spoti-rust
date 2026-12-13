//! Parsers for YouTube Music's InnerTube responses.
//!
//! The renderer tree is walked structurally (no regexes over the JSON text).
//! A response whose envelope is wrong is an *error*, never an empty list.

use crate::model::*;
use anyhow::{anyhow, bail, Result};
use serde_json::Value;

// ───────────────────────────── generic helpers ─────────────────────────────

pub fn runs_text(v: &Value) -> String {
    if let Some(t) = v["simpleText"].as_str() {
        return t.to_string();
    }
    v["runs"]
        .as_array()
        .map(|runs| runs.iter().filter_map(|r| r["text"].as_str()).collect::<String>())
        .unwrap_or_default()
}

fn runs(v: &Value) -> &[Value] {
    v["runs"].as_array().map(|a| a.as_slice()).unwrap_or(&[])
}

/// Depth-first search for the first value under `key`.
pub fn find_first_key<'a>(v: &'a Value, key: &str) -> Option<&'a Value> {
    match v {
        Value::Object(m) => {
            if let Some(x) = m.get(key) {
                return Some(x);
            }
            m.values().find_map(|x| find_first_key(x, key))
        }
        Value::Array(a) => a.iter().find_map(|x| find_first_key(x, key)),
        _ => None,
    }
}

/// Every value under `key`, in document order. Does not descend into matches.
pub fn find_all_key<'a>(v: &'a Value, key: &str, out: &mut Vec<&'a Value>) {
    match v {
        Value::Object(m) => {
            for (k, x) in m {
                if k == key {
                    out.push(x);
                } else {
                    find_all_key(x, key, out);
                }
            }
        }
        Value::Array(a) => a.iter().for_each(|x| find_all_key(x, key, out)),
        _ => {}
    }
}

fn page_type(nav: &Value) -> Option<&str> {
    nav["browseEndpoint"]["browseEndpointContextSupportedConfigs"]["browseEndpointContextMusicConfig"]
        ["pageType"]
        .as_str()
}

fn kind_of_page_type(pt: &str) -> Option<Kind> {
    match pt {
        "MUSIC_PAGE_TYPE_ALBUM" | "MUSIC_PAGE_TYPE_AUDIOBOOK" => Some(Kind::Album),
        "MUSIC_PAGE_TYPE_ARTIST" | "MUSIC_PAGE_TYPE_USER_CHANNEL" | "MUSIC_PAGE_TYPE_LIBRARY_ARTIST" => {
            Some(Kind::Artist)
        }
        "MUSIC_PAGE_TYPE_PLAYLIST" => Some(Kind::Playlist),
        _ => None,
    }
}

/// Largest thumbnail under `v`, resized if the host supports it.
fn best_thumb(v: &Value) -> Option<String> {
    let list = find_first_key(v, "thumbnails")?.as_array()?;
    let url = list
        .iter()
        .max_by_key(|t| t["width"].as_u64().unwrap_or(0))?["url"]
        .as_str()?;
    Some(resize_thumb(url, 544))
}

/// googleusercontent URLs end in `=w60-h60-l90-rj`; ask for a bigger one.
pub fn resize_thumb(url: &str, px: u32) -> String {
    if (url.contains("googleusercontent.com") || url.contains("ggpht.com")) && url.contains("=w") {
        if let Some(i) = url.rfind("=w") {
            return format!("{}=w{px}-h{px}-l90-rj", &url[..i]);
        }
    }
    url.to_string()
}

pub fn parse_duration(s: &str) -> Option<u32> {
    let parts: Vec<&str> = s.trim().split(':').collect();
    if parts.len() < 2 || parts.len() > 3 {
        return None;
    }
    let mut total = 0u32;
    for p in &parts {
        if p.is_empty() || !p.chars().all(|c| c.is_ascii_digit()) {
            return None;
        }
        total = total.checked_mul(60)?.checked_add(p.parse().ok()?)?;
    }
    Some(total)
}

#[derive(Default)]
struct Meta {
    artists: Vec<ArtistRef>,
    album: Option<String>,
    album_id: Option<String>,
    duration: Option<u32>,
    plain: Vec<String>,
}

fn read_meta(runs_list: &[&Value], meta: &mut Meta) {
    for r in runs_list {
        let text = r["text"].as_str().unwrap_or("").trim();
        if text.is_empty() || text == "•" || text == "&" || text == "," {
            continue;
        }
        let nav = &r["navigationEndpoint"];
        match page_type(nav).and_then(kind_of_page_type) {
            Some(Kind::Artist) => {
                if !meta.artists.iter().any(|a| a.name == text) {
                    meta.artists.push(ArtistRef {
                        name: text.to_string(),
                        id: nav["browseEndpoint"]["browseId"].as_str().map(String::from),
                    });
                }
            }
            Some(Kind::Album) => {
                meta.album = Some(text.to_string());
                meta.album_id = nav["browseEndpoint"]["browseId"].as_str().map(String::from);
            }
            _ => {
                if let Some(d) = parse_duration(text) {
                    meta.duration = Some(d);
                } else {
                    meta.plain.push(text.to_string());
                }
            }
        }
    }
}

fn is_explicit(r: &Value) -> bool {
    r["badges"]
        .as_array()
        .map(|b| {
            b.iter()
                .any(|x| x["musicInlineBadgeRenderer"]["icon"]["iconType"] == "MUSIC_EXPLICIT_BADGE")
        })
        .unwrap_or(false)
}

/// Turn a navigation endpoint into (kind, id, playlist_id).
fn endpoint_target(nav: &Value) -> Option<(Kind, String, Option<String>)> {
    if let Some(w) = nav.get("watchEndpoint") {
        let id = w["videoId"].as_str()?;
        return Some((Kind::Song, id.to_string(), w["playlistId"].as_str().map(String::from)));
    }
    if nav.get("browseEndpoint").is_some() {
        let kind = kind_of_page_type(page_type(nav)?)?;
        let id = nav["browseEndpoint"]["browseId"].as_str()?;
        return Some((kind, id.to_string(), None));
    }
    if let Some(w) = nav.get("watchPlaylistEndpoint") {
        let pid = w["playlistId"].as_str()?;
        return Some((Kind::Playlist, format!("VL{pid}"), Some(pid.to_string())));
    }
    None
}

fn overlay_playlist(r: &Value, overlay_key: &str) -> Option<String> {
    let play = &r[overlay_key]["musicItemThumbnailOverlayRenderer"]["content"]["musicPlayButtonRenderer"]
        ["playNavigationEndpoint"];
    play["watchPlaylistEndpoint"]["playlistId"]
        .as_str()
        .or_else(|| play["watchEndpoint"]["playlistId"].as_str())
        .map(String::from)
}

// ───────────────────────────── item renderers ─────────────────────────────

/// A row in a list (search results, album/playlist tracks, artist songs).
pub fn parse_responsive(r: &Value) -> Option<Item> {
    let cols: Vec<&Value> = r["flexColumns"]
        .as_array()?
        .iter()
        .map(|c| &c["musicResponsiveListItemFlexColumnRenderer"]["text"])
        .collect();
    let first = *cols.first()?;
    let title = runs_text(first);
    if title.is_empty() {
        return None;
    }

    let video_id = r["playlistItemData"]["videoId"]
        .as_str()
        .or_else(|| runs(first).iter().find_map(|x| x["navigationEndpoint"]["watchEndpoint"]["videoId"].as_str()))
        .or_else(|| {
            r["overlay"]["musicItemThumbnailOverlayRenderer"]["content"]["musicPlayButtonRenderer"]
                ["playNavigationEndpoint"]["watchEndpoint"]["videoId"]
                .as_str()
        });

    let mut meta = Meta::default();
    let rest: Vec<&Value> = cols.iter().skip(1).flat_map(|c| runs(c).iter()).collect();
    read_meta(&rest, &mut meta);
    if let Some(fixed) = r["fixedColumns"].as_array() {
        let fx: Vec<&Value> = fixed
            .iter()
            .flat_map(|c| runs(&c["musicResponsiveListItemFixedColumnRenderer"]["text"]).iter())
            .collect();
        read_meta(&fx, &mut meta);
    }

    let thumb = best_thumb(&r["thumbnail"]);
    let playlist_id = overlay_playlist(r, "overlay");

    if let Some(id) = video_id {
        let mut subtitle = meta.artists.iter().map(|a| a.name.clone()).collect::<Vec<_>>().join(", ");
        if let Some(al) = &meta.album {
            if !subtitle.is_empty() {
                subtitle.push_str(" • ");
            }
            subtitle.push_str(al);
        }
        if subtitle.is_empty() {
            subtitle = meta
                .plain
                .iter()
                .filter(|p| !matches!(p.as_str(), "Song" | "Video" | "Episode"))
                .cloned()
                .collect::<Vec<_>>()
                .join(" • ");
        }
        return Some(Item {
            kind: Kind::Song,
            id: id.to_string(),
            title,
            subtitle,
            artists: meta.artists,
            album: meta.album,
            album_id: meta.album_id,
            duration: meta.duration,
            thumb,
            playlist_id,
            explicit: is_explicit(r),
        });
    }

    // Not playable directly: an album/artist/playlist row.
    let nav = &r["navigationEndpoint"];
    let (kind, id, _) = endpoint_target(nav)?;
    Some(Item {
        kind,
        id,
        title,
        subtitle: runs_text(cols.get(1).copied().unwrap_or(&Value::Null)),
        artists: meta.artists,
        album: None,
        album_id: None,
        duration: None,
        thumb,
        playlist_id,
        explicit: is_explicit(r),
    })
}

/// A card in a carousel (home, artist page).
pub fn parse_two_row(r: &Value) -> Option<Item> {
    let title = runs_text(&r["title"]);
    if title.is_empty() {
        return None;
    }
    let (kind, id, mut playlist_id) = endpoint_target(&r["navigationEndpoint"])?;
    let mut meta = Meta::default();
    let sub: Vec<&Value> = runs(&r["subtitle"]).iter().collect();
    read_meta(&sub, &mut meta);
    if playlist_id.is_none() {
        playlist_id = overlay_playlist(r, "thumbnailOverlay");
    }
    Some(Item {
        kind,
        id,
        title,
        subtitle: runs_text(&r["subtitle"]),
        artists: meta.artists,
        album: None,
        album_id: None,
        duration: meta.duration,
        thumb: best_thumb(&r["thumbnailRenderer"]),
        playlist_id,
        explicit: is_explicit(r),
    })
}

/// An entry of the "up next" queue returned by `next`.
pub fn parse_panel_video(r: &Value) -> Option<Item> {
    let id = r["videoId"].as_str()?;
    let title = runs_text(&r["title"]);
    if title.is_empty() {
        return None;
    }
    let mut meta = Meta::default();
    let by: Vec<&Value> = runs(&r["longBylineText"]).iter().collect();
    read_meta(&by, &mut meta);
    let duration = parse_duration(&runs_text(&r["lengthText"]));
    let mut subtitle = meta.artists.iter().map(|a| a.name.clone()).collect::<Vec<_>>().join(", ");
    if subtitle.is_empty() {
        subtitle = runs_text(&r["shortBylineText"]);
    }
    Some(Item {
        kind: Kind::Song,
        id: id.to_string(),
        title,
        subtitle,
        artists: meta.artists,
        album: meta.album,
        album_id: meta.album_id,
        duration,
        thumb: best_thumb(&r["thumbnail"]),
        playlist_id: r["navigationEndpoint"]["watchEndpoint"]["playlistId"].as_str().map(String::from),
        explicit: false,
    })
}

fn item_from_entry(e: &Value) -> Option<Item> {
    if let Some(r) = e.get("musicResponsiveListItemRenderer") {
        parse_responsive(r)
    } else if let Some(r) = e.get("musicTwoRowItemRenderer") {
        parse_two_row(r)
    } else if let Some(r) = e.get("playlistPanelVideoRenderer") {
        parse_panel_video(r)
    } else {
        None
    }
}

// ───────────────────────────── shelves ─────────────────────────────

fn entries_to_items(contents: &Value) -> Vec<Item> {
    contents
        .as_array()
        .map(|a| a.iter().filter_map(item_from_entry).collect())
        .unwrap_or_default()
}

fn card_shelf(card: &Value) -> Option<Shelf> {
    let title_run = runs(&card["title"]).first()?;
    let (kind, id, playlist_id) = endpoint_target(&title_run["navigationEndpoint"])?;
    let mut meta = Meta::default();
    let sub: Vec<&Value> = runs(&card["subtitle"]).iter().collect();
    read_meta(&sub, &mut meta);
    let top = Item {
        kind,
        id,
        title: runs_text(&card["title"]),
        subtitle: runs_text(&card["subtitle"]),
        artists: meta.artists,
        album: meta.album,
        album_id: meta.album_id,
        duration: meta.duration,
        thumb: best_thumb(&card["thumbnail"]),
        playlist_id,
        explicit: false,
    };
    let top_artist = (top.kind == Kind::Artist).then(|| ArtistRef { name: top.title.clone(), id: Some(top.id.clone()) });
    let mut items = vec![top];
    for mut it in entries_to_items(&card["contents"]) {
        if it.is_song() && it.artists.is_empty() {
            if let Some(a) = &top_artist {
                it.artists = vec![a.clone()];
                it.subtitle = a.name.clone();
            }
        }
        items.push(it);
    }
    Some(Shelf { title: "Top result".into(), subtitle: String::new(), items })
}

pub fn collect_shelves(v: &Value, out: &mut Vec<Shelf>) {
    match v {
        Value::Object(m) => {
            for (k, val) in m {
                match k.as_str() {
                    "musicCarouselShelfRenderer" => {
                        let h = &val["header"]["musicCarouselShelfBasicHeaderRenderer"];
                        let items = entries_to_items(&val["contents"]);
                        if !items.is_empty() {
                            out.push(Shelf {
                                title: runs_text(&h["title"]),
                                subtitle: runs_text(&h["strapline"]),
                                items,
                            });
                        }
                    }
                    "musicShelfRenderer" | "musicPlaylistShelfRenderer" => {
                        let items = entries_to_items(&val["contents"]);
                        if !items.is_empty() {
                            out.push(Shelf { title: runs_text(&val["title"]), subtitle: String::new(), items });
                        }
                    }
                    "gridRenderer" => {
                        let items = entries_to_items(&val["items"]);
                        if !items.is_empty() {
                            out.push(Shelf {
                                title: runs_text(&val["header"]["gridHeaderRenderer"]["title"]),
                                subtitle: String::new(),
                                items,
                            });
                        }
                    }
                    "musicCardShelfRenderer" => {
                        if let Some(s) = card_shelf(val) {
                            out.push(s);
                        }
                    }
                    _ => collect_shelves(val, out),
                }
            }
        }
        Value::Array(a) => a.iter().for_each(|x| collect_shelves(x, out)),
        _ => {}
    }
}

// ───────────────────────────── responses ─────────────────────────────

fn check_envelope(v: &Value, what: &str) -> Result<()> {
    if let Some(msg) = v["error"]["message"].as_str() {
        bail!("{what}: server said: {msg}");
    }
    if v.get("contents").is_none() && v.get("continuationContents").is_none() {
        bail!("{what}: unexpected response shape (no `contents`)");
    }
    Ok(())
}

pub fn parse_home(v: &Value) -> Result<Home> {
    check_envelope(v, "home")?;
    let mut shelves = Vec::new();
    collect_shelves(v, &mut shelves);
    let continuation = v["contents"]["singleColumnBrowseResultsRenderer"]["tabs"][0]["tabRenderer"]["content"]
        ["sectionListRenderer"]["continuations"][0]["nextContinuationData"]["continuation"]
        .as_str()
        .or_else(|| {
            v["continuationContents"]["sectionListContinuation"]["continuations"][0]["nextContinuationData"]
                ["continuation"]
                .as_str()
        })
        .map(String::from);
    let chips = v["contents"]["singleColumnBrowseResultsRenderer"]["tabs"][0]["tabRenderer"]["content"]["sectionListRenderer"]
        ["header"]["chipCloudRenderer"]["chips"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|c| {
                    let c = &c["chipCloudChipRenderer"];
                    let label = c["text"]["runs"][0]["text"].as_str()?;
                    let params = c["navigationEndpoint"]["browseEndpoint"]["params"].as_str()?;
                    Some(MoodChip { label: label.to_string(), params: params.to_string() })
                })
                .collect()
        })
        .unwrap_or_default();
    Ok(Home { shelves, continuation, chips })
}

pub fn parse_search(v: &Value) -> Result<Vec<Shelf>> {
    check_envelope(v, "search")?;
    let mut shelves = Vec::new();
    collect_shelves(v, &mut shelves);

    // The current layout lists results as bare rows, one `itemSectionRenderer`
    // each, after the top-result card. Group them by what they are.
    let mut sections = Vec::new();
    find_all_key(v, "itemSectionRenderer", &mut sections);
    let mut groups: Vec<(Kind, Vec<Item>)> = Vec::new();
    for s in sections {
        for item in entries_to_items(&s["contents"]) {
            match groups.iter_mut().find(|(k, _)| *k == item.kind) {
                Some((_, list)) => list.push(item),
                None => groups.push((item.kind, vec![item])),
            }
        }
    }
    for (kind, items) in groups {
        let title = match kind {
            Kind::Song => "Songs",
            Kind::Album => "Albums",
            Kind::Artist => "Artists",
            Kind::Playlist => "Playlists",
        };
        shelves.push(Shelf { title: title.into(), subtitle: String::new(), items });
    }
    Ok(shelves)
}

/// Any browse response that is just a stack of shelves (explore, charts, new releases, a mood).
pub fn parse_shelves(v: &Value, what: &str) -> Result<Vec<Shelf>> {
    check_envelope(v, what)?;
    let mut shelves = Vec::new();
    collect_shelves(v, &mut shelves);
    Ok(shelves)
}

/// The "Moods & genres" tiles, grouped by their section header ("Moods & moments", "Genres", ...).
pub fn parse_categories(v: &Value) -> Result<Vec<Category>> {
    check_envelope(v, "categories")?;
    let mut cats = Vec::new();
    let mut grids = Vec::new();
    find_all_key(v, "gridRenderer", &mut grids);
    for g in grids {
        let section = {
            let s = runs_text(&g["header"]["gridHeaderRenderer"]["title"]);
            if s.is_empty() { "Moods & genres".to_string() } else { s }
        };
        if let Some(items) = g["items"].as_array() {
            for it in items {
                if let Some(b) = it.get("musicNavigationButtonRenderer") {
                    let ep = &b["clickCommand"]["browseEndpoint"];
                    if let Some(bid) = ep["browseId"].as_str() {
                        let title = runs_text(&b["buttonText"]);
                        if !title.is_empty() {
                            cats.push(Category {
                                section: section.clone(),
                                title,
                                browse_id: bid.to_string(),
                                params: ep["params"].as_str().map(String::from),
                                color: b["solid"]["leftStripeColor"].as_u64().map(|c| c as u32),
                            });
                        }
                    }
                }
            }
        }
    }
    if cats.is_empty() {
        let mut found = Vec::new();
        find_all_key(v, "musicNavigationButtonRenderer", &mut found);
        cats = found
            .into_iter()
            .filter_map(|b| {
                let ep = &b["clickCommand"]["browseEndpoint"];
                Some(Category {
                    section: "Moods & genres".to_string(),
                    title: runs_text(&b["buttonText"]),
                    browse_id: ep["browseId"].as_str()?.to_string(),
                    params: ep["params"].as_str().map(String::from),
                    color: b["solid"]["leftStripeColor"].as_u64().map(|c| c as u32),
                })
            })
            .filter(|c| !c.title.is_empty())
            .collect();
    }
    if cats.is_empty() {
        bail!("categories: no tiles found");
    }
    Ok(cats)
}

pub fn parse_suggestions(v: &Value) -> Vec<String> {
    let mut found = Vec::new();
    find_all_key(v, "searchSuggestionRenderer", &mut found);
    found.iter().map(|s| runs_text(&s["suggestion"])).filter(|s| !s.is_empty()).collect()
}

/// The official music videos (OMV) in a search response, best-ranked first.
pub fn music_video_ids(v: &Value) -> Vec<String> {
    let mut found = Vec::new();
    find_all_key(v, "watchEndpoint", &mut found);
    let mut out: Vec<String> = Vec::new();
    for w in found {
        let t = w["watchEndpointMusicSupportedConfigs"]["watchEndpointMusicConfig"]["musicVideoType"].as_str();
        if let (Some("MUSIC_VIDEO_TYPE_OMV"), Some(id)) = (t, w["videoId"].as_str()) {
            if !out.iter().any(|o| o == id) {
                out.push(id.to_string());
            }
        }
    }
    out
}

pub fn parse_next(v: &Value) -> Result<Vec<Item>> {
    check_envelope(v, "next")?;
    let mut panels = Vec::new();
    find_all_key(v, "playlistPanelVideoRenderer", &mut panels);
    let items: Vec<Item> = panels.into_iter().filter_map(parse_panel_video).collect();
    if items.is_empty() {
        bail!("next: response had no queue entries");
    }
    Ok(items)
}

/// The token that fetches the next batch of a long list (playlist, liked songs).
pub fn list_continuation(v: &Value) -> Option<String> {
    for key in ["musicPlaylistShelfRenderer", "musicShelfRenderer", "musicPlaylistShelfContinuation", "musicShelfContinuation"] {
        if let Some(shelf) = find_first_key(v, key) {
            if let Some(a) = shelf["contents"].as_array() {
                if let Some(t) = a.iter().find_map(|e| {
                    e["continuationItemRenderer"]["continuationEndpoint"]["continuationCommand"]["token"].as_str()
                }) {
                    return Some(t.to_string());
                }
            }
            if let Some(t) = shelf["continuations"][0]["nextContinuationData"]["continuation"].as_str() {
                return Some(t.to_string());
            }
        }
    }
    // new-style append action
    if let Some(items) = find_first_key(v, "continuationItems").and_then(|x| x.as_array()) {
        return items.iter().find_map(|e| {
            e["continuationItemRenderer"]["continuationEndpoint"]["continuationCommand"]["token"].as_str().map(String::from)
        });
    }
    None
}

/// A continuation response: more rows plus the next token, if any.
pub fn parse_continuation(v: &Value) -> Result<(Vec<Item>, Option<String>)> {
    let contents = find_first_key(v, "continuationItems")
        .or_else(|| find_first_key(v, "musicPlaylistShelfContinuation").map(|c| &c["contents"]))
        .or_else(|| find_first_key(v, "musicShelfContinuation").map(|c| &c["contents"]))
        .ok_or_else(|| anyhow!("continuation: response had no items"))?;
    let items = entries_to_items(contents);
    Ok((items, list_continuation(v)))
}

pub fn parse_browse(v: &Value, browse_id: &str) -> Result<Page> {
    check_envelope(v, "browse")?;
    let mut page = Page { id: browse_id.to_string(), ..Default::default() };
    page.kind = Some(if browse_id.starts_with("UC") {
        Kind::Artist
    } else if browse_id.starts_with("MPRE") {
        Kind::Album
    } else {
        Kind::Playlist
    });

    if let Some(h) = find_first_key(v, "musicResponsiveHeaderRenderer") {
        page.title = runs_text(&h["title"]);
        page.subtitle = runs_text(&h["subtitle"]);
        let mut meta = Meta::default();
        let strap: Vec<&Value> = runs(&h["straplineTextOne"]).iter().collect();
        read_meta(&strap, &mut meta);
        page.artists = meta.artists;
        if page.artists.is_empty() {
            let name = runs_text(&h["straplineTextOne"]);
            if !name.is_empty() {
                page.artists.push(ArtistRef { name, id: None });
            }
        }
        page.thumb = best_thumb(&h["thumbnail"]);
        if let Some(d) = find_first_key(&h["description"], "description") {
            page.description = runs_text(d);
        }
        if let Some(buttons) = h["buttons"].as_array() {
            page.play_playlist_id = buttons.iter().find_map(|b| {
                b["musicPlayButtonRenderer"]["playNavigationEndpoint"]["watchPlaylistEndpoint"]["playlistId"]
                    .as_str()
                    .map(String::from)
            });
        }
    } else {
        for key in [
            "musicImmersiveHeaderRenderer",
            "musicVisualHeaderRenderer",
            "musicDetailHeaderRenderer",
            "musicEditablePlaylistDetailHeaderRenderer",
        ] {
            let h = &v["header"][key];
            if h.is_null() {
                continue;
            }
            let h = if key == "musicEditablePlaylistDetailHeaderRenderer" {
                h["header"].get("musicDetailHeaderRenderer").unwrap_or(h)
            } else {
                h
            };
            page.title = runs_text(&h["title"]);
            page.subtitle = runs_text(&h["subtitle"]);
            page.thumb = best_thumb(&h["foregroundThumbnail"])
                .or_else(|| best_thumb(&h["thumbnail"]))
                .or_else(|| best_thumb(h));
            page.description = runs_text(&h["description"]);
            break;
        }
    }
    let micro = &v["microformat"]["microformatDataRenderer"];
    if page.title.is_empty() {
        page.title = micro["title"].as_str().unwrap_or("").to_string();
    }
    if page.thumb.is_none() {
        page.thumb = best_thumb(&micro["thumbnail"]);
    }
    if page.subtitle.is_empty() {
        page.subtitle = micro["description"].as_str().unwrap_or("").lines().next().unwrap_or("").to_string();
    }
    // Playlist responses can come without a header at all; the caller knows
    // the title from the card that was clicked. Albums and artists always have one.
    if page.title.is_empty() && page.kind != Some(Kind::Playlist) {
        bail!("browse: page has no title (unrecognised layout)");
    }

    collect_shelves(v, &mut page.shelves);
    page.continuation = list_continuation(v);

    // Album tracks don't repeat artist/cover; fill them in from the header.
    if page.kind == Some(Kind::Album) {
        for shelf in &mut page.shelves {
            for it in shelf.items.iter_mut().filter(|i| i.is_song()) {
                if it.thumb.is_none() {
                    it.thumb = page.thumb.clone();
                }
                if it.artists.is_empty() {
                    it.artists = page.artists.clone();
                    it.subtitle = page.artists.iter().map(|a| a.name.as_str()).collect::<Vec<_>>().join(", ");
                }
                if it.album.is_none() {
                    it.album = Some(page.title.clone());
                    it.album_id = Some(page.id.clone());
                }
            }
        }
    }
    Ok(page)
}

// ───────────────────────────── player ─────────────────────────────

pub fn parse_player(
    v: &Value,
    video_id: &str,
    client: &'static str,
    user_agent: &str,
) -> Result<StreamInfo> {
    let status = v["playabilityStatus"]["status"]
        .as_str()
        .ok_or_else(|| anyhow!("player: response has no playabilityStatus"))?;
    if status != "OK" {
        let reason = v["playabilityStatus"]["reason"].as_str().unwrap_or("no reason given");
        return Err(crate::client::Unplayable { status: status.to_string(), reason: reason.to_string() }.into());
    }
    let formats = v["streamingData"]["adaptiveFormats"]
        .as_array()
        .ok_or_else(|| anyhow!("player: no adaptiveFormats"))?;
    let mut best: Option<(&Value, i64)> = None;
    for f in formats {
        let mime = f["mimeType"].as_str().unwrap_or("");
        // AAC in MP4 is what the decoder handles; skip Opus/WebM and anything ciphered.
        if !mime.starts_with("audio/mp4") || f["url"].as_str().is_none() {
            continue;
        }
        let itag = f["itag"].as_i64().unwrap_or(0);
        let score = f["bitrate"].as_i64().unwrap_or(0) + if itag == 140 { 1_000_000 } else { 0 };
        if best.map(|(_, s)| score > s).unwrap_or(true) {
            best = Some((f, score));
        }
    }
    let (f, _) = best.ok_or_else(|| anyhow!("player: no direct AAC audio format"))?;
    let url = f["url"].as_str().unwrap().to_string();
    let expires = url
        .split(['?', '&'])
        .find_map(|kv| kv.strip_prefix("expire="))
        .and_then(|e| e.parse().ok());
    Ok(StreamInfo {
        video_id: video_id.to_string(),
        url,
        itag: f["itag"].as_u64().unwrap_or(0) as u32,
        mime: f["mimeType"].as_str().unwrap_or("").to_string(),
        bitrate: f["bitrate"].as_u64().unwrap_or(0) as u32,
        content_length: f["contentLength"].as_str().and_then(|s| s.parse().ok()),
        duration: v["videoDetails"]["lengthSeconds"].as_str().and_then(|s| s.parse().ok()),
        user_agent: user_agent.to_string(),
        client,
        expires,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str) -> Value {
        let p = format!("{}/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
        serde_json::from_str(&std::fs::read_to_string(p).unwrap()).unwrap()
    }

    #[test]
    fn durations() {
        assert_eq!(parse_duration("3:21"), Some(201));
        assert_eq!(parse_duration("1:02:03"), Some(3723));
        assert_eq!(parse_duration("1.2B plays"), None);
        assert_eq!(parse_duration("2001"), None);
    }

    #[test]
    fn home_has_shelves() {
        let h = parse_home(&fixture("home.json")).unwrap();
        assert!(h.shelves.len() >= 2, "{}", h.shelves.len());
        assert!(h.continuation.is_some(), "home should offer a continuation");
        let labels: Vec<_> = h.chips.iter().map(|c| c.label.as_str()).collect();
        for m in ["Relax", "Energize", "Workout", "Focus", "Commute"] {
            assert!(labels.contains(&m), "missing mood chip {m}: {labels:?}");
        }
        assert!(h.shelves.iter().all(|s| !s.items.is_empty() && !s.title.is_empty()));
    }

    #[test]
    fn music_videos_in_search() {
        assert_eq!(music_video_ids(&fixture("search_all.json")), vec!["HhZaHf8RP6g".to_string()]);
        assert!(music_video_ids(&fixture("search_songs.json")).is_empty());
    }

    #[test]
    fn search_songs() {
        let s = parse_search(&fixture("search_songs.json")).unwrap();
        let songs: Vec<_> = s.iter().flat_map(|s| &s.items).collect();
        assert!(songs.len() >= 10);
        let first = songs[0];
        assert_eq!(first.kind, Kind::Song);
        assert_eq!(first.id.len(), 11);
        assert!(first.title.starts_with("Instant Crush"));
        assert_eq!(first.artists[0].name, "Daft Punk");
        assert!(first.thumb.is_some());
    }

    #[test]
    fn search_all_has_mixed_kinds() {
        let s = parse_search(&fixture("search_all.json")).unwrap();
        let kinds: std::collections::HashSet<_> = s.iter().flat_map(|s| &s.items).map(|i| i.kind).collect();
        assert!(kinds.contains(&Kind::Song));
        assert!(kinds.contains(&Kind::Album));
        assert!(kinds.contains(&Kind::Artist));
        assert_eq!(s[0].title, "Top result");
    }

    #[test]
    fn album_page() {
        let p = parse_browse(&fixture("album.json"), "MPREb_7ltM34kr0mH").unwrap();
        assert_eq!(p.title, "Discovery");
        assert_eq!(p.kind, Some(Kind::Album));
        assert!(p.artists.iter().any(|a| a.name == "Daft Punk"), "{:?}", p.artists);
        let t = p.tracks();
        assert_eq!(t.len(), 14);
        assert_eq!(t[0].title, "One More Time");
        assert!(t[0].duration.is_some());
        assert!(t[0].thumb.is_some());
        assert!(p.play_playlist_id.is_some());
    }

    #[test]
    fn artist_page() {
        let p = parse_browse(&fixture("artist.json"), "UC0qsj4puQcCufYMP17L_tMA").unwrap();
        assert_eq!(p.title, "Jonathan Titou");
        assert!(!p.shelves.is_empty());
    }

    #[test]
    fn playlist_page() {
        let p = parse_browse(&fixture("playlist.json"), "VLPLHjah-Ded2-QoJ9elu_TrqWIuCDdfW4p5").unwrap();
        assert!(p.tracks().len() >= 10, "{}", p.tracks().len());
        assert!(p.tracks().iter().all(|t| t.id.len() == 11));
    }

    #[test]
    fn next_queue() {
        let q = parse_next(&fixture("next.json")).unwrap();
        assert!(q.len() >= 10);
        assert_eq!(q[0].id, "khnokW3Mw24");
        assert!(q[0].duration.is_some());
    }

    #[test]
    fn explore_and_charts_and_new_releases() {
        let e = parse_shelves(&fixture("explore.json"), "explore").unwrap();
        assert!(e.len() >= 3, "{}", e.len());
        let n = parse_shelves(&fixture("new_releases.json"), "new").unwrap();
        assert!(n[0].items.len() >= 20);
        assert!(n[0].items.iter().all(|i| i.kind == Kind::Album));
        let c = parse_shelves(&fixture("charts.json"), "charts").unwrap();
        assert!(!c.is_empty());
    }

    #[test]
    fn categories() {
        let c = parse_categories(&fixture("moods.json")).unwrap();
        assert!(c.len() >= 20);
        assert!(c[0].params.is_some());
        assert_eq!(c[0].section, "Moods & moments");
    }

    #[test]
    fn wrong_envelope_is_an_error() {
        assert!(parse_home(&serde_json::json!({"foo": 1})).is_err());
        assert!(parse_search(&serde_json::json!({"error": {"message": "boom"}})).is_err());
    }

    #[test]
    fn playlist_continuation_new_and_old_style() {
        use serde_json::json;
        let row = |id: &str| json!({"musicResponsiveListItemRenderer": {
            "playlistItemData": {"videoId": id},
            "flexColumns": [{"musicResponsiveListItemFlexColumnRenderer": {"text": {"runs": [{"text": format!("Song {id}")}]}}}]
        }});
        let tok = json!({"continuationItemRenderer": {"continuationEndpoint": {"continuationCommand": {"token": "NEXT"}}}});
        let new_style = json!({"onResponseReceivedActions": [{"appendContinuationItemsAction":
            {"continuationItems": [row("a"), row("b"), tok]}}]});
        let (items, next) = parse_continuation(&new_style).unwrap();
        assert_eq!(items.len(), 2);
        assert_eq!(next.as_deref(), Some("NEXT"));
        let old_style = json!({"continuationContents": {"musicPlaylistShelfContinuation": {
            "contents": [row("c")], "continuations": [{"nextContinuationData": {"continuation": "OLD"}}]}}});
        let (items, next) = parse_continuation(&old_style).unwrap();
        assert_eq!(items[0].id, "c");
        assert_eq!(next.as_deref(), Some("OLD"));
        let last = json!({"onResponseReceivedActions": [{"appendContinuationItemsAction": {"continuationItems": [row("z")]}}]});
        assert_eq!(parse_continuation(&last).unwrap().1, None);
        // a first page that carries a token inside its shelf
        let page = json!({"contents": {"musicPlaylistShelfRenderer": {"contents": [row("a"), tok]}}});
        assert_eq!(list_continuation(&page).as_deref(), Some("NEXT"));
    }
}
