//! Integration tests exercise actual handlers, keys and independent SQLCipher
//! stores. Only the Tauri window and the network queues are simulated.
use super::*;
use anyhow::Result;
use protocol::Msg;
use state::{AppState, ControlConn};
use std::{fs, path::PathBuf, sync::Arc};
use tokio::sync::mpsc;
type Node = Arc<AppState>;
struct Lab(PathBuf);
impl Lab {
    fn new() -> Self {
        Self(std::env::temp_dir().join(format!("lan-share-test-{}", uuid::Uuid::new_v4())))
    }
    fn node(&self, seed: u8) -> Result<Node> {
        let dir = self.0.join(seed.to_string());
        fs::create_dir_all(&dir)?;
        let db_path = dir.join("test.db");
        let db = security::open_encrypted(&db_path, &[seed; 32])?;
        let identity = security::Identity::from_master(&[seed; 32])?;
        let node = Arc::new(AppState::from_parts(
            tauri::test::mock_app().handle().clone(),
            db_path,
            identity,
            db,
        )?);
        {
            let mut cfg = node.settings.write().unwrap();
            cfg.notifications_enabled = false;
            cfg.download_dir = dir.join("downloads").display().to_string();
        }
        Ok(node)
    }
}
impl Drop for Lab {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
struct Link<'a> {
    a: &'a Node,
    b: &'a Node,
    ab: mpsc::Receiver<Msg>,
    ba: mpsc::Receiver<Msg>,
}
fn attach(a: &Node, b: &Node) -> Result<mpsc::Receiver<Msg>> {
    let (tx, rx) = mpsc::channel(32);
    let pk = openssl::pkey::PKey::private_key_from_raw_bytes(&*b.identity.noise, openssl::pkey::Id::X25519)?
        .raw_public_key()?;
    security::remember(
        &a.db.lock().unwrap(),
        &b.profile(),
        "127.0.0.1",
        1001,
        &hex::encode(pk),
        &b.identity.public,
    )?;
    a.conns.lock().unwrap().insert(
        b.device_id.clone(),
        ControlConn {
            conn_id: 1,
            tx,
            ip: "127.0.0.1".into(),
            port: 1001,
            profile: b.profile(),
        },
    );
    Ok(rx)
}
impl<'a> Link<'a> {
    fn new(a: &'a Node, b: &'a Node) -> Result<Self> {
        Ok(Self {
            a,
            b,
            ab: attach(a, b)?,
            ba: attach(b, a)?,
        })
    }
    fn drain(&mut self) {
        for _ in 0..100 {
            let mut count = 0;
            while let Ok(m) = self.ab.try_recv() {
                network::handle_control_msg(self.b, &self.a.device_id, m);
                count += 1;
            }
            while let Ok(m) = self.ba.try_recv() {
                network::handle_control_msg(self.a, &self.b.device_id, m);
                count += 1;
            }
            if count == 0 {
                return;
            }
        }
        panic!("queues failed to converge")
    }
}
impl Drop for Link<'_> {
    fn drop(&mut self) {
        self.a.conns.lock().unwrap().remove(&self.b.device_id);
        self.b.conns.lock().unwrap().remove(&self.a.device_id);
    }
}
#[test]
fn signed_group_relay_and_membership() -> Result<()> {
    let lab = Lab::new();
    let (a, b, c) = (lab.node(1)?, lab.node(2)?, lab.node(3)?);
    let mut ab = Link::new(&a, &b)?;
    let mut ac = Link::new(&a, &c)?;
    let id = chat::create_group(
        &a,
        "Локальная группа".into(),
        None,
        vec![b.device_id.clone(), c.device_id.clone()],
    )?;
    ab.drain();
    ac.drain();
    drop(ac);
    let mut bc = Link::new(&b, &c)?;
    chat::send_text(&a, &id, "Через второй узел".into())?;
    ab.drain();
    bc.drain();
    let get = || chat_db::last_message(&c.db.lock().unwrap(), &id);
    let mut signed = get()?.unwrap();
    assert_eq!(signed.body, "Через второй узел");
    signed.body = "Изменённый текст".into();
    signed.seq += 1;
    signed.lamport += 1;
    signed.id = uuid::Uuid::new_v4().to_string();
    chat::on_messages(&c, &b.device_id, id.clone(), vec![signed]);
    assert_eq!(get()?.unwrap().body, "Через второй узел");
    drop(bc);
    chat::remove_member(&a, &id, &c.device_id)?;
    ab.drain();
    let mut bc = Link::new(&b, &c)?;
    chat::on_peer_connected(&b, &c.device_id);
    bc.drain();
    assert!(!chat_db::members(&c.db.lock().unwrap(), &id)?
        .iter()
        .any(|m| m.device_id == c.device_id));
    Ok(())
}
#[test]
fn offline_mail_and_recovery_without_sender() -> Result<()> {
    let lab = Lab::new();
    let (a, b, c) = (lab.node(11)?, lab.node(12)?, lab.node(13)?);
    let ac = Link::new(&a, &c)?;
    let id = chat::open_direct(&a, &c.device_id)?;
    drop(ac);
    let mut ab = Link::new(&a, &b)?;
    let bc = Link::new(&b, &c)?;
    drop(bc);
    assert!(!b.settings().host_replicas);
    b.settings.write().unwrap().host_replicas = true;
    replica::maintain(&b, 0)?;
    ab.drain();
    let path = lab.0.join("original.bin");
    let bytes = vec![49; vault::BLOCK + 25];
    fs::write(&path, &bytes)?;
    chat::send_files(&a, &id, vec![path.display().to_string()])?;
    fs::remove_file(path)?;
    replica::maintain(&a, 0)?;
    ab.drain();
    assert_eq!(vault::report(&a)?.files[0].copies, 2);
    assert!(vault::report(&b)?.files.is_empty());
    assert_eq!(vault::report(&b)?.foreign, vault::usage(&b.db.lock().unwrap())?.1);
    drop(ab);
    drop(a);
    let mut bc = Link::new(&b, &c)?;
    replica::maintain(&b, 40)?;
    mailbox::step(&b)?;
    bc.drain();
    let message = chat_db::last_message(&c.db.lock().unwrap(), &id)?.expect("forwarded manifest");
    chat::request_file(&c, &id, &message.id)?;
    replica::maintain(&c, 1)?;
    bc.drain();
    replica::maintain(&c, 2)?;
    bc.drain();
    let copy = chat_db::get_message(&c.db.lock().unwrap(), &message.id)?.unwrap();
    assert_eq!(copy.file_state, "downloaded");
    assert_eq!(fs::read(copy.local_path.unwrap())?, bytes);
    let m = message.manifest.unwrap();
    fs::write(c.vault.root.join(&m.blocks[0]), b"broken")?;
    replica::maintain(&c, 40)?;
    bc.drain();
    assert_eq!(c.vault.read(&m.blocks[0])?.len(), vault::BLOCK + 40);
    Ok(())
}
#[test]
fn pending_download_survives_restart() -> Result<()> {
    let lab = Lab::new();
    let (a, b) = (lab.node(17)?, lab.node(18)?);
    let mut ab = Link::new(&a, &b)?;
    let path = lab.0.join("restart.bin");
    fs::write(&path, b"restart payload")?;
    let ids = transfer::send_files(&a, &b.device_id, vec![path.display().to_string()])?;
    ab.drain();
    transfer::respond_offer(&b, &ids[0], true)?;
    ab.drain();
    drop(ab);
    drop(b);
    let b = lab.node(18)?;
    transfer::restore(&b)?;
    let mut ab = Link::new(&a, &b)?;
    replica::maintain(&a, 0)?;
    ab.drain();
    replica::maintain(&b, 0)?;
    ab.drain();
    replica::maintain(&b, 1)?;
    ab.drain();
    assert_eq!(b.get_transfer(&ids[0]).unwrap().snapshot().status, "completed");
    assert_eq!(a.get_transfer(&ids[0]).unwrap().snapshot().status, "completed");
    Ok(())
}

#[tokio::test]
async fn pair_compare_and_reconnect() -> Result<()> {
    use std::{sync::atomic::Ordering, time::Duration};
    use tokio::{
        net::{TcpListener, TcpStream},
        time::timeout,
    };
    let lab = Lab::new();
    let (a, b) = (lab.node(20)?, lab.node(21)?);
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;
    a.tcp_port.store(1111, Ordering::SeqCst);
    b.tcp_port.store(2222, Ordering::SeqCst);
    timeout(Duration::from_secs(10), async {
        for pass in 0..3 {
            let (client, (server, _)) = tokio::try_join!(TcpStream::connect(addr), listener.accept())?;
            let confirm = async {
                if pass == 2 {
                    return Ok::<_, anyhow::Error>(());
                }
                loop {
                    let left = a.connection_request_views();
                    let right = b.connection_request_views();
                    if !left.is_empty() && !right.is_empty() {
                        let code = &left[0].code;
                        assert_eq!(code, &right[0].code);
                        assert_eq!(code.len(), 12);
                        assert!(network::respond_connection(&a, &b.device_id, "wrong", true).is_err());
                        network::respond_connection(&a, &b.device_id, code, pass == 1)?;
                        network::respond_connection(&b, &a.device_id, code, pass == 1)?;
                        break;
                    }
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }
                Ok(())
            };
            let (left, right, confirmed) = tokio::join!(
                network::pair(&a, client, "127.0.0.1", Some(&b.device_id)),
                network::pair(&b, server, "127.0.0.1", None),
                confirm
            );
            confirmed?;
            if pass == 0 {
                assert!(left.is_err() && right.is_err());
                assert!(!a.is_trusted(&b.device_id));
            } else {
                assert_eq!(left?.1.device_id, b.device_id);
                assert_eq!(right?.1.device_id, a.device_id);
            }
        }
        Ok::<_, anyhow::Error>(())
    })
    .await??;
    Ok(())
}
#[test]
fn cancel_does_not_restart_download() -> Result<()> {
    let lab = Lab::new();
    let (a, b) = (lab.node(22)?, lab.node(23)?);
    let mut link = Link::new(&a, &b)?;
    let path = lab.0.join("cancel.bin");
    fs::write(&path, [15; 48])?;
    let id = transfer::send_files(&a, &b.device_id, vec![path.display().to_string()])?.remove(0);
    link.drain();
    transfer::respond_offer(&b, &id, true)?;
    transfer::cancel(&b, &id)?;
    link.drain();
    replica::maintain(&a, 0)?;
    link.drain();
    replica::maintain(&b, 1)?;
    link.drain();
    let report = vault::report(&b)?;
    assert!(report.files[0].paused);
    assert_eq!(report.files[0].local, 0);
    Ok(())
}
#[test]
fn three_copies_and_recover_with_index() -> Result<()> {
    let lab = Lab::new();
    let (a, b, c) = (lab.node(31)?, lab.node(32)?, lab.node(33)?);
    let mut ab = Link::new(&a, &b)?;
    let mut ac = Link::new(&a, &c)?;
    for s in [&b, &c] {
        s.settings.write().unwrap().host_replicas = true;
        replica::maintain(s, 0)?;
    }
    ab.drain();
    ac.drain();
    let path = lab.0.join("report.txt");
    fs::write(&path, "encrypted report")?;
    let (_, m) = vault::import(&a, &path)?;
    for tick in 0..3 {
        replica::maintain(&a, tick)?;
        ab.drain();
        ac.drain();
    }
    assert_eq!(vault::report(&a)?.files[0].copies, 3);
    let (index, code) = recovery::backup(&a)?;
    drop(ab);
    drop(ac);
    drop(a);
    let recovered = lab.node(34)?;
    assert_eq!(recovery::import(&recovered, &index, &code)?, 1);
    let mut link = Link::new(&b, &recovered)?;
    replica::maintain(&b, 0)?;
    link.drain();
    replica::maintain(&recovered, 1)?;
    link.drain();
    let p = vault::export(&recovered, "report.txt", &m)?;
    assert_eq!(fs::read_to_string(p)?, "encrypted report");
    Ok(())
}
