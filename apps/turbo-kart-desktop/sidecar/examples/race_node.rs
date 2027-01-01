//! One player's race networking without Holochain, for scripts/host-leaves-test.mjs: a real
//! iroh endpoint and `realtime::Session`, driven over stdin/stdout. Frames are a big-endian
//! u32 length, then 'j' + JSON or 'b' + one TKR2 packet. Test tool only: the admission, which
//! the app builds from Holochain's signed records, is whatever the script says.
use holochain_moq_mesh::{MeshTransport, RaceId};
use holochain_moq_mesh_iroh::{iroh_endpoint, IrohConfig, IrohMeshTransport, Reach};
use holochain_moq_turbo_kart::{Lobby, LobbyAccess};
use holochain_moq_turbo_kart_client::race::{RaceAdmission, RaceMember};
use serde_json::{json, Value};
use std::sync::Arc;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::mpsc;
use turbo_kart_sidecar::{binary::Packet, realtime::Session};

fn frame(kind: u8, body: &[u8]) -> Vec<u8> {
    let mut f = (body.len() as u32 + 1).to_be_bytes().to_vec();
    f.push(kind);
    f.extend_from_slice(body);
    f
}

fn admission(v: &Value, local: &str) -> anyhow::Result<RaceAdmission> {
    let text = |v: &Value, k: &str| v[k].as_str().unwrap_or_default().to_string();
    let mut members = Vec::new();
    for m in v["members"].as_array().into_iter().flatten() {
        members.push(RaceMember {
            agent: text(m, "agent"),
            endpoint_id: serde_json::from_value(m["endpoint_id"].clone())?,
            character_id: text(m, "character_id"),
            endpoints: vec![serde_json::from_value(m["endpoint"].clone())?],
        });
    }
    let host = text(v, "host");
    Ok(RaceAdmission {
        lobby: "test-lobby".into(),
        race_id: RaceId::new(text(v, "race_id"))?,
        host: host.clone(),
        local: local.into(),
        host_epoch: 1,
        taken_at_ms: 0,
        config: Lobby {
            name: "test".into(),
            host,
            max_players: members.len() as u8,
            track_id: text(v, "track_id"),
            class: "100cc".into(),
            laps: v["laps"].as_u64().unwrap_or(1) as u8,
            relay_urls: vec![],
            access: LobbyAccess::Public,
        },
        members,
    })
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let n: u8 = std::env::args().nth(1).unwrap_or_default().parse()?;
    let agent = holo_hash::AgentPubKey::from_raw_32(vec![n; 32]).to_string();
    let mesh = IrohMeshTransport::bind(IrohConfig::new(Reach::DirectOnly), &agent).await?;
    let (out, mut lines) = mpsc::channel::<Vec<u8>>(1024);
    tokio::spawn(async move {
        let mut w = tokio::io::stdout();
        while let Some(f) = lines.recv().await {
            if w.write_all(&f).await.is_err() || w.flush().await.is_err() { break; }
        }
    });
    let (tx, mut packets) = mpsc::channel::<Packet>(1024);
    let deliver = out.clone();
    tokio::spawn(async move { while let Some(p) = packets.recv().await { if deliver.send(frame(b'b', &p.bytes())).await.is_err() { break; } } });
    let me = json!({ "agent": agent, "endpoint_id": mesh.endpoint().id().as_bytes(), "endpoint": iroh_endpoint(&mesh.endpoint().addr())? });
    out.send(frame(b'j', me.to_string().as_bytes())).await?;

    let mut session: Option<Session> = None;
    let mut stdin = tokio::io::stdin();
    while let Ok(n) = stdin.read_u32().await {
        let mut b = vec![0; n as usize];
        stdin.read_exact(&mut b).await?;
        if b[0] == b'b' {
            let Ok(p) = Packet::parse(&b[1..]) else { continue };
            if p.kind != 1 { continue; }
            let result = match session.as_mut() { Some(s) => s.send(&p), None => continue };
            out.send(frame(b'b', &p.reply(result).bytes())).await?;
            continue;
        }
        let v: Value = serde_json::from_slice(&b[1..])?;
        match v["cmd"].as_str() {
            Some("start") if session.is_none() => session = Some(Session::start(mesh.endpoint(), admission(&v, &agent)?, 1, tx.clone()).map_err(|e| anyhow::anyhow!(e.message))?),
            Some("ready") => if let Some(r) = session.as_ref().and_then(|s| s.race.as_ref()) { Arc::clone(r).renderer_ready() },
            Some("stop") => if let Some(s) = session.take() { s.stop().await },
            _ => {}
        }
        let status = session.as_ref().map_or_else(|| json!({ "state": "disconnected", "realtime_active": false }), |s| s.status(0));
        out.send(frame(b'j', json!({ "id": v["id"], "status": status }).to_string().as_bytes())).await?;
    }
    Ok(())
}
