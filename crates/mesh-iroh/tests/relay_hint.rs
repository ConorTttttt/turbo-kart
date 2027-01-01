//! The directory names only a relay, never an IP address. Players who know
//! each other by that hint alone must still get a direct path: iroh exchanges
//! their addresses over the relayed, authenticated connection.

mod common;

use std::time::Duration;

use anyhow::Result;
use common::*;
use holochain_moq_mesh::{ConnectionKind, MeshConfig};
use holochain_moq_mesh_iroh::{iroh_addr, iroh_endpoint, EndpointAddr, Reach};

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_relay_hint_alone_becomes_a_direct_path() -> Result<()> {
    init_tracing();
    let (map, _relay) = local_relay().await?;
    let mut bound = bind(2, || Reach::DirectAndRelay(map.clone())).await?;
    for b in &mut bound {
        let url = b.addr.relay_urls().next().expect("home relay").clone();
        let record = iroh_endpoint(&EndpointAddr::new(b.addr.id).with_relay_url(url))?;
        assert!(!record.address.contains("ip:"), "{}", record.address);
        b.addr = iroh_addr(&record)?;
        assert_eq!(b.addr.ip_addrs().count(), 0);
    }

    let nodes = start(bound, MeshConfig::default())?;
    wait_full(&nodes, Duration::from_secs(20)).await?;
    let direct = || {
        nodes
            .iter()
            .flat_map(|n| n.mesh.peers())
            .all(|p| p.connected && p.kind == Some(ConnectionKind::Direct))
    };
    tokio::time::timeout(Duration::from_secs(20), async {
        while !direct() {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("still relayed: {:?}", nodes[0].mesh.peers()));

    for n in nodes {
        n.mesh.close().await;
    }
    Ok(())
}
