//! Serves a fake Live Client Data API on https://127.0.0.1:2999 so the
//! overlay can be tested without running League of Legends.
//!
//! ```text
//! cargo run --example mockgame            (then start Counterbuild)
//! cargo run --example mockgame -- --speed 60 --addr 127.0.0.1:2999
//! ```

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use serde_json::{json, Value};

/// A self-signed certificate for 127.0.0.1, only for this test server. The
/// overlay doesn't check the game's certificate, so it is not a secret.
const CERT: &str = "-----BEGIN CERTIFICATE-----\nMIIDGjCCAgKgAwIBAgIUBAwBfgftmRWQeIVn3O7iupxgnR4wDQYJKoZIhvcNAQEL\nBQAwFDESMBAGA1UEAwwJMTI3LjAuMC4xMB4XDTI2MTEyMjE2NTUyMFoXDTM2MTEx\nOTE2NTUyMFowFDESMBAGA1UEAwwJMTI3LjAuMC4xMIIBIjANBgkqhkiG9w0BAQEF\nAAOCAQ8AMIIBCgKCAQEAl1qrVE4OMjJPbqEOqYsE671jcsBX4LJuoPUWjHmJ60Ce\ndSll7sQMShsAJ2FlK96X6Co0yeFubggpCXiRIJsjfkXjVwxGdR7ZsqFaiNvimqXn\nDcG/USQU1ysT0V0Jftzy1+iHy2/4LLaLpT+Q5Xbi0Ugy2qR7f2ukdpB7n1AdOnrT\nQcyXTG+lcy37MerjQJo/IaccVWE5qqQWE/+XLuCIgTvdfRvbnsd+7rKMVvuz5Z/b\nzIp0OJjOjkB2xqDHXn8ZSd6N844PN8PSEA2yVJ2hgYoFDKiUZl2iSHx8iVK91eXV\nRsh+e2oYHfYYVOs0WhQ9mpVVr8Oe20GvGGQGevIdwwIDAQABo2QwYjAdBgNVHQ4E\nFgQUp4yIYuVboOjW5k1jM1ysiglMj0swHwYDVR0jBBgwFoAUp4yIYuVboOjW5k1j\nM1ysiglMj0swDwYDVR0TAQH/BAUwAwEB/zAPBgNVHREECDAGhwR/AAABMA0GCSqG\nSIb3DQEBCwUAA4IBAQAtDXBC0W2swptTE27DeCa/y4SE93n0EtoExh2yF23a21Es\nZKzE4Ir7VVTtKSdQTn6LMIXHOlEIWHxfOTgU43MXBf8z8QfeBtT8snrlYMzHldrI\n4cnXbUsDMhQAclGDkIHprqvi0KSU4qIuszLhpovFD4Y1lPIvqT+mdBZRSQV9gShy\noIGy24PhCgAksjjFO6HIxx22U1odH5OKjxKEN48+P4WAZgKhjmc1XcLJmrd5eC/D\nE+SaQ1Jgola7MawpDK/IRxYmo6cxldtLZqJ1OhgwzxU+YYbPRRsAjxwGgHx3OpIp\nQ4IcLYUI+ag3ELAN9drl73+zvHXBMTCMwK5EElEP\n-----END CERTIFICATE-----";
const KEY: &str = "-----BEGIN PRIVATE KEY-----\nMIIEvQIBADANBgkqhkiG9w0BAQEFAASCBKcwggSjAgEAAoIBAQCXWqtUTg4yMk9u\noQ6piwTrvWNywFfgsm6g9RaMeYnrQJ51KWXuxAxKGwAnYWUr3pfoKjTJ4W5uCCkJ\neJEgmyN+ReNXDEZ1HtmyoVqI2+KapecNwb9RJBTXKxPRXQl+3PLX6IfLb/gstoul\nP5DlduLRSDLapHt/a6R2kHufUB06etNBzJdMb6VzLfsx6uNAmj8hpxxVYTmqpBYT\n/5cu4IiBO919G9uex37usoxW+7Pln9vMinQ4mM6OQHbGoMdefxlJ3o3zjg83w9IQ\nDbJUnaGBigUMqJRmXaJIfHyJUr3V5dVGyH57ahgd9hhU6zRaFD2alVWvw57bQa8Y\nZAZ68h3DAgMBAAECggEAAvdreT0IaTJ0PRpaA7euUoKFQvgDIOvOYEg9d2ZgbiR3\nlptHnKzqAr/RunPdvETiHFJLc5OACxcM2tsqmQWBZhWvlYKvlNcUdDxWXm1U3SwY\nQbxE6C25XNhCzK0ypPJmrhWoJ7QbnKC9TvFWgTDZ1DlCieeEZiRxdkNxsNcso3tC\nFmb9mwYmmkb1QoyifglxXhloxUNcSZIwJ5cwynELC3Az830RR+Q6XwoZPenEVbKR\n/vPWrotJnMjM3hP1wlSH1YzI6qTQO+HBjcEzNsnFwJd8Mz1CLB+31ppIeaK6rD5O\nJVVOU4OihMg9y1mYMEphx0gdisObVimtJpFwHNcENQKBgQDE/re2ysqKjmT9/m2J\nHoH9YLqUYsORiKZVq7i4p8LzYn1+q4Qu4QXm6s8Q5Zm3JQ9WMreCQsIdDGOM4PWx\nJpjEQyeplJidTjLyjHXmVXuuHRCpGTvXjKS9PXR91mZ2ifR3osxO47rgnCbV5WT1\nZ9rODIQ0z/JsLB7dvjWIRWjATQKBgQDEsEgx6tLrLQTfAXyL7H8Dw1wqJJ0mAQMW\ncvhec54IniVuIGliNiGajYLEFc2PPopnmg5oxB6b9/cXXJWx0DTSxJ97J7T++jWb\nWf0MEt2uwsuDEYb2kjITg/tS60ixIUwRrg8v7WQTDURuqXFpUfk/ZDw2Uq7/gpcL\n5cXsqkzeTwKBgAjXGW11ikNPgo63ZTj7CoBRX+4axIX6aOR9UUvQE3qSl+kgT00/\nQeGL9gDfHNfQLPEEU6Hf1xAwpyMCUWRCxCZCkTwV9AdTJAwoa34LpgI5Qa8k97+D\niz0Gzfx7q5t0M2lO//YmWBOOTlvY8H/myjXm7+Pi1REvpa7zwzk7TCkdAoGBAK8e\nfMjk2HHHHWUoP6mdIOFK2Q40ly41DHi6WGRP8E6f75eDiBCHPZgLknffKav19OiV\nA2tH4jDfr8G/DxDH3aAirBPMoJu8TmpIzsInMfTdPrEts8ppE+jIQ8Xp8kiy6rV7\nEc6MP+OullUoy+8HqzFDn1CGgYTA0pcnNvemENaFAoGAFmiXKrtrZeULy+V921em\nxZ/hgknmT1DrhpAmMyx1HgNvLp39+wgld1qT/1BMh86GcJBsfyWroc1fp0jfoHnl\nY9jL9HiE7jgHR27PZKRxKvb1Pd/WTSEsLBU9dO+hUSemqFLQPAAjqVi9i92fp64u\n4SUh9fDeOFZaKtnwV5cDeEo=\n-----END PRIVATE KEY-----";

struct Player {
    champ: &'static str,
    team: &'static str,
    pos: &'static str,
    keystone: i32,
    level: i32,
    items: Vec<i32>,
    buys: Vec<i32>,
    kills: i32,
    deaths: i32,
}

fn mk(
    champ: &'static str,
    team: &'static str,
    pos: &'static str,
    keystone: i32,
    items: &[i32],
    buys: &[i32],
) -> Player {
    Player {
        champ,
        team,
        pos,
        keystone,
        level: 1,
        items: items.to_vec(),
        buys: buys.to_vec(),
        kills: 0,
        deaths: 0,
    }
}

fn game(players: &mut [Player], gt: f64) -> Value {
    let minute = gt / 60.0;
    for (i, p) in players.iter_mut().enumerate() {
        p.level = (1 + (minute / 1.6) as i32).min(18);
        let bought = ((minute / 6.0) as usize).min(p.buys.len());
        if bought > 0 {
            p.items = p.buys[..bought].to_vec();
        } else {
            p.items.retain(|&id| id < 3000 || id == 3865);
        }
        if i == 5 {
            // Zed snowballs.
            p.kills = (minute / 2.5) as i32;
            p.deaths = (minute / 12.0) as i32;
        }
    }
    let all: Vec<Value> = players
        .iter()
        .map(|p| {
            let items: Vec<Value> = p.items.iter().enumerate().map(|(j, id)| json!({"itemID": id, "count": 1, "slot": j})).collect();
            json!({
                "championName": p.champ, "rawChampionName": format!("game_character_displayname_{}", p.champ),
                "level": p.level, "position": p.pos, "riotId": format!("{}#MOCK", p.champ),
                "summonerName": format!("{}#MOCK", p.champ), "team": p.team, "items": items,
                "scores": {"kills": p.kills, "deaths": p.deaths, "assists": 0},
                "runes": {"keystone": {"id": p.keystone}},
            })
        })
        .collect();
    let me = &players[0];
    json!({
        "activePlayer": {
            "riotId": format!("{}#MOCK", me.champ), "summonerName": format!("{}#MOCK", me.champ), "level": me.level,
            "currentGold": ((gt * 2.1) as i64 % 1600) as f64,
            "championStats": {
                "abilityPower": 18.0 + 35.0 * minute / 6.0, "attackDamage": 53.0, "armor": 21.0 + 4.2 * (me.level - 1) as f64,
                "magicResist": 30.0, "maxHealth": 590.0 + 104.0 * (me.level - 1) as f64, "critChance": 0.0,
                "attackSpeed": 0.668, "resourceType": "MANA",
            },
        },
        "allPlayers": all,
        "gameData": {"gameMode": "CLASSIC", "gameTime": gt, "mapNumber": 11},
    })
}

fn main() {
    let mut addr = "127.0.0.1:2999".to_string();
    let mut speed = 20.0;
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--addr" => addr = args.next().expect("--addr needs a value"),
            "--speed" => {
                speed = args
                    .next()
                    .and_then(|v| v.parse().ok())
                    .expect("--speed needs a number")
            }
            _ => {
                eprintln!("usage: mockgame [--addr 127.0.0.1:2999] [--speed 20]");
                std::process::exit(2);
            }
        }
    }
    let players = Arc::new(Mutex::new(vec![
        mk(
            "Ahri",
            "ORDER",
            "MIDDLE",
            8112,
            &[1056, 2003],
            &[3020, 1058, 3157, 3118],
        ),
        mk("Darius", "ORDER", "TOP", 8010, &[1054], &[]),
        mk("LeeSin", "ORDER", "JUNGLE", 8010, &[], &[]),
        mk("Jinx", "ORDER", "BOTTOM", 8008, &[1055], &[]),
        mk("Thresh", "ORDER", "UTILITY", 8439, &[3865], &[]),
        mk(
            "Zed",
            "CHAOS",
            "MIDDLE",
            8112,
            &[1055],
            &[3142, 3047, 6696, 3814],
        ),
        mk(
            "Aatrox",
            "CHAOS",
            "TOP",
            8010,
            &[1055],
            &[6692, 3047, 6333, 3053],
        ),
        mk(
            "Vladimir",
            "CHAOS",
            "JUNGLE",
            8010,
            &[],
            &[4633, 3020, 3089, 3157],
        ),
        mk(
            "Caitlyn",
            "CHAOS",
            "BOTTOM",
            8008,
            &[1055],
            &[3508, 3006, 3031, 3036],
        ),
        mk(
            "Soraka",
            "CHAOS",
            "UTILITY",
            8214,
            &[3865],
            &[3869, 6617, 3158, 3107],
        ),
    ]));
    let id = native_tls::Identity::from_pkcs8(CERT.as_bytes(), KEY.as_bytes())
        .expect("test certificate");
    let tls = Arc::new(native_tls::TlsAcceptor::new(id).expect("TLS"));
    let l = TcpListener::bind(&addr).unwrap_or_else(|e| panic!("listen on {addr}: {e}"));
    let start = Instant::now();
    println!("mock Live Client API on https://{addr}/liveclientdata/allgamedata (x{speed} speed)");
    for s in l.incoming().flatten() {
        let (tls, players) = (tls.clone(), players.clone());
        std::thread::spawn(move || {
            let Ok(mut s) = tls.accept(s) else { return };
            loop {
                let mut r = BufReader::new(&mut s);
                let mut line = String::new();
                if r.read_line(&mut line).unwrap_or(0) == 0 {
                    return;
                }
                let mut len = 0;
                loop {
                    let mut h = String::new();
                    if r.read_line(&mut h).unwrap_or(0) == 0 {
                        return;
                    }
                    let h = h.trim_end();
                    if h.is_empty() {
                        break;
                    }
                    if let Some(v) = h.to_lowercase().strip_prefix("content-length:") {
                        len = v.trim().parse().unwrap_or(0);
                    }
                }
                let mut body = vec![0; len];
                if r.read_exact(&mut body).is_err() {
                    return;
                }
                let (status, body) =
                    if line.split_whitespace().nth(1) == Some("/liveclientdata/allgamedata") {
                        let gt = start.elapsed().as_secs_f64() * speed;
                        ("200 OK", game(&mut players.lock().unwrap(), gt).to_string())
                    } else {
                        ("404 Not Found", String::new())
                    };
                let resp = format!("HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}", body.len());
                if s.write_all(resp.as_bytes()).is_err() {
                    return;
                }
            }
        });
    }
}
