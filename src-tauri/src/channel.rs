//! Noise XX authenticates persistent X25519 keys. The transcript also binds
//! the Ed25519 key used for relayed events. No cleartext fallback.
use crate::security::{verify, Identity};
use anyhow::{ensure, Result};
use std::sync::{Arc, Mutex};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt, DuplexStream},
    net::TcpStream,
};

pub struct Channel {
    pub stream: DuplexStream,
    pub noise: String,
    pub signing: String,
    pub code: String,
}
pub async fn start(mut socket: TcpStream, identity: &Identity, dial: bool) -> Result<Channel> {
    socket.set_nodelay(true)?;
    let builder = snow::Builder::new("Noise_XX_25519_ChaChaPoly_SHA256".parse()?)
        .prologue(b"lanshare/2")
        .local_private_key(&*identity.noise);
    let mut hs = if dial {
        builder.build_initiator()?
    } else {
        builder.build_responder()?
    };
    let mut buf = vec![0; 65535];
    let mut clear = vec![0; 65535];
    for stage in 0..3 {
        if (stage % 2 == 0) == dial {
            let n = hs.write_message(if stage == 0 { &[] } else { identity.public.as_bytes() }, &mut buf)?;
            socket.write_u16(n as u16).await?;
            socket.write_all(&buf[..n]).await?;
        } else {
            let n = socket.read_u16().await? as usize;
            socket.read_exact(&mut buf[..n]).await?;
            let got = hs.read_message(&buf[..n], &mut clear)?;
            ensure!(got == if stage == 0 { 0 } else { 64 }, "Неверный формат ключа");
        }
    }
    let signing = String::from_utf8(clear[..64].to_vec())?;
    let noise = hex::encode(hs.get_remote_static().ok_or_else(|| anyhow::anyhow!("Нет ключа"))?);
    let transcript = hs.get_handshake_hash().to_vec();
    let code = format!(
        "{:012}",
        u64::from_be_bytes(transcript[..8].try_into()?) % 1_000_000_000_000
    );
    let proof = identity.sign(&transcript)?;
    let mut transport = hs.into_transport_mode()?;
    let n = transport.write_message(proof.as_bytes(), &mut buf)?;
    socket.write_u16(n as u16).await?;
    socket.write_all(&buf[..n]).await?;
    let n = socket.read_u16().await? as usize;
    socket.read_exact(&mut buf[..n]).await?;
    let got = transport.read_message(&buf[..n], &mut clear)?;
    verify(&signing, &transcript, std::str::from_utf8(&clear[..got])?)?;

    let (stream, bridge) = tokio::io::duplex(128 * 1024);
    let (mut local_in, mut local_out) = tokio::io::split(bridge);
    let (mut rx, mut tx) = socket.into_split();
    let lock = Arc::new(Mutex::new(transport));
    tokio::spawn(async move {
        let send = async {
            let mut plain = vec![0; 60 * 1024];
            let mut enc = vec![0; 65535];
            loop {
                let n = local_in.read(&mut plain).await?;
                if n == 0 {
                    return Ok::<_, anyhow::Error>(());
                }
                let len = lock.lock().unwrap().write_message(&plain[..n], &mut enc)?;
                tx.write_u16(len as u16).await?;
                tx.write_all(&enc[..len]).await?;
            }
        };
        let recv = async {
            loop {
                let n = rx.read_u16().await? as usize;
                ensure!(n > 16, "Пустая запись");
                rx.read_exact(&mut buf[..n]).await?;
                let count = lock.lock().unwrap().read_message(&buf[..n], &mut clear)?;
                local_out.write_all(&clear[..count]).await?;
            }
            #[allow(unreachable_code)]
            Ok::<_, anyhow::Error>(())
        };
        tokio::select! { _=send=>{}, _=recv=>{} }
    });
    Ok(Channel {
        stream,
        noise,
        signing,
        code,
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn pair_and_stream() -> Result<()> {
        let server = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
        let a = Identity::from_master(&[1; 32])?;
        let b = Identity::from_master(&[2; 32])?;
        let (x, y) = tokio::try_join!(TcpStream::connect(server.local_addr()?), server.accept())?;
        let (mut left, mut right) = tokio::try_join!(start(x, &a, true), start(y.0, &b, false))?;
        assert_eq!(left.code, right.code);
        assert_eq!(left.signing, b.public);
        assert_eq!(right.signing, a.public);
        let payload = vec![23; 524288];
        let mut out = vec![0; payload.len()];
        tokio::try_join!(left.stream.write_all(&payload), right.stream.read_exact(&mut out))?;
        assert_eq!(payload, out);
        Ok(())
    }
}
