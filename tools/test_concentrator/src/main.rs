use clap::Parser;
use futures::io::{AsyncReadExt, AsyncWriteExt};
use network_transport::Frame;
use tokio::net::{TcpListener, TcpStream};
use tokio_util::compat::{TokioAsyncReadCompatExt, Compat};
use yamux::{Config, Connection, Mode, Stream};

#[derive(Parser, Debug)]
#[command(name = "test_concentrator")]
#[command(about = "Test concentrator for chitin-esp-node development")]
struct Args {
    /// Port to listen on
    #[arg(short, long, default_value_t = 5555)]
    port: u16,

    /// Artificial latency in milliseconds (0 = no delay)
    #[arg(short, long, default_value_t = 0)]
    latency_ms: u64,

    /// Send a bad CRC frame every N pongs (0 = never)
    #[arg(long, default_value_t = 0)]
    bad_crc_every: u32,
}

async fn handle_stream(mut stream: Stream, latency_ms: u64, bad_crc_every: u32) {
    println!("  Stream opened");
    let mut pong_count: u32 = 0;

    loop {
        let mut header = [0u8; 16];
        if let Err(e) = stream.read_exact(&mut header).await {
            println!("  Stream header read error: {}", e);
            return;
        }

        let len_words = u16::from_le_bytes([header[14], header[15]]) as usize;
        let wire_bytes = len_words * 4;
        let mut payload = vec![0u8; wire_bytes];
        if let Err(e) = stream.read_exact(&mut payload).await {
            println!("  Stream payload read error: {}", e);
            return;
        }

        let mut full_frame = header.to_vec();
        full_frame.extend_from_slice(&payload);

        if let Some((frame, _)) = Frame::decode(&full_frame) {
            println!(
                "  Received: from={:#x} to={:#x} payload_len={}",
                frame.from_ep(),
                frame.to_ep(),
                frame.payload.len()
            );

            // Simple "Ping" detection for JSONL: check if it contains "Ping"
            let payload_str = std::str::from_utf8(&frame.payload).unwrap_or("");
            if payload_str.contains("\"Ping\"") {
                // Add artificial latency
                if latency_ms > 0 {
                    tokio::time::sleep(tokio::time::Duration::from_millis(latency_ms)).await;
                }

                pong_count += 1;

                // Optionally send a bad CRC frame
                if bad_crc_every > 0 && pong_count % bad_crc_every == 0 {
                    println!("  Sending bad CRC pong (intentional)");
                    let pong = frame.reply_jsonl(frame.to_ep(), "{\"type\":\"Pong\"}");
                    let mut encoded = pong.encode();
                    // Corrupt the checksum (last 4 bytes)
                    encoded[2] ^= 0xFF;
                    if let Err(e) = stream.write_all(&encoded).await {
                        println!("  Send error: {}", e);
                        return;
                    }
                } else {
                    // Normal pong: echo back
                    let pong = frame.reply_jsonl(frame.to_ep(), "{\"type\":\"Pong\"}");
                    let encoded = pong.encode();
                    if let Err(e) = stream.write_all(&encoded).await {
                        println!("  Send error: {}", e);
                        return;
                    }
                    if let Err(e) = stream.flush().await {
                        println!("  Flush error: {}", e);
                        return;
                    }
                }

                println!("  Pong #{} sent", pong_count);
            }
        } else {
            println!("  Frame decode error");
        }
    }
}

async fn handle_connection(tcp: TcpStream, args: Args) {
    println!("New connection from {}", tcp.peer_addr().unwrap());

    let config = Config::default();
    // In yamux 0.13, WindowUpdateMode is part of the Config directly or has a different API
    // Let's keep it default for now if it doesn't compile.

    let mut connection = Connection::new(tcp.compat(), config, Mode::Server);

    // Drive the yamux connection: accept incoming streams
    while let Some(Ok(stream)) = futures::future::poll_fn(|cx| connection.poll_next_inbound(cx)).await {
        let latency = args.latency_ms;
        let bad_crc = args.bad_crc_every;
        tokio::spawn(async move {
            handle_stream(stream, latency, bad_crc).await;
        });
    }
    println!("Connection closed");
}

#[tokio::main]
async fn main() {
    let args = Args::parse();
    let addr = format!("0.0.0.0:{}", args.port);

    println!("Test concentrator listening on {}", addr);
    if args.latency_ms > 0 {
        println!("  Artificial latency: {}ms", args.latency_ms);
    }
    if args.bad_crc_every > 0 {
        println!("  Bad CRC every {} pongs", args.bad_crc_every);
    }

    let listener = TcpListener::bind(&addr).await.expect("Failed to bind");

    loop {
        match listener.accept().await {
            Ok((tcp, _)) => {
                let thread_args = Args {
                    port: args.port,
                    latency_ms: args.latency_ms,
                    bad_crc_every: args.bad_crc_every,
                };
                tokio::spawn(handle_connection(tcp, thread_args));
            }
            Err(e) => {
                eprintln!("Accept error: {}", e);
            }
        }
    }
}
