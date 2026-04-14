use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};

use clap::Parser;
use network_transport::{Frame, MsgType};
use yamux::{Config, Connection, Mode};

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

fn handle_stream(mut stream: yamux::Stream, latency_ms: u64, bad_crc_every: u32) {
    println!("  Stream opened");
    let mut pong_count: u32 = 0;

    loop {
        let mut buf = [0u8; 16];
        match stream.read_exact(&mut buf) {
            Ok(()) => {}
            Err(e) => {
                println!("  Stream read error: {}", e);
                return;
            }
        }

        match Frame::decode(&buf) {
            Ok(frame) => {
                println!(
                    "  Received: type={:?} seq={} payload={:?}",
                    frame.msg_type(),
                    frame.sequence(),
                    frame.payload()
                );

                if frame.msg_type() == MsgType::Ping {
                    // Add artificial latency
                    if latency_ms > 0 {
                        std::thread::sleep(std::time::Duration::from_millis(latency_ms));
                    }

                    pong_count += 1;

                    // Optionally send a bad CRC frame
                    if bad_crc_every > 0 && pong_count % bad_crc_every == 0 {
                        println!("  Sending bad CRC pong (intentional)");
                        let pong = Frame::new(
                            MsgType::Pong,
                            frame.stream_id(),
                            frame.sequence(),
                            *frame.payload(),
                        );
                        let mut encoded = pong.encode();
                        // Corrupt the checksum (last 4 bytes)
                        encoded[12] ^= 0xFF;
                        if let Err(e) = stream.write_all(&encoded) {
                            println!("  Send error: {}", e);
                            return;
                        }
                    } else {
                        // Normal pong: echo back with swapped msg_type
                        let pong = Frame::new(
                            MsgType::Pong,
                            frame.stream_id(),
                            frame.sequence(),
                            *frame.payload(),
                        );
                        let encoded = pong.encode();
                        if let Err(e) = stream.write_all(&encoded) {
                            println!("  Send error: {}", e);
                            return;
                        }
                        if let Err(e) = stream.flush() {
                            println!("  Flush error: {}", e);
                            return;
                        }
                    }

                    println!("  Pong #{} sent", pong_count);
                }
            }
            Err(e) => {
                println!("  Frame decode error: {:?}", e);
            }
        }
    }
}

fn handle_connection(tcp: TcpStream, args: &Args) {
    println!("New connection from {}", tcp.peer_addr().unwrap());

    let mut config = Config::default();
    config.set_window_update_mode(yamux::WindowUpdateMode::OnRead);

    let mut connection = Connection::new(tcp, config, Mode::Server);

    // Drive the yamux connection: accept incoming streams
    loop {
        use futures::executor::block_on;
        use futures::StreamExt;

        match block_on(connection.next()) {
            Some(Ok(stream)) => {
                let latency = args.latency_ms;
                let bad_crc = args.bad_crc_every;
                std::thread::spawn(move || {
                    handle_stream(stream, latency, bad_crc);
                });
            }
            Some(Err(e)) => {
                println!("Yamux error: {}", e);
                break;
            }
            None => {
                println!("Connection closed");
                break;
            }
        }
    }
}

fn main() {
    let args = Args::parse();
    let addr = format!("0.0.0.0:{}", args.port);

    println!("Test concentrator listening on {}", addr);
    if args.latency_ms > 0 {
        println!("  Artificial latency: {}ms", args.latency_ms);
    }
    if args.bad_crc_every > 0 {
        println!("  Bad CRC every {} pongs", args.bad_crc_every);
    }

    let listener = TcpListener::bind(&addr).expect("Failed to bind");

    for stream in listener.incoming() {
        match stream {
            Ok(tcp) => {
                let port = args.port;
                let latency = args.latency_ms;
                let bad_crc = args.bad_crc_every;
                let thread_args = Args {
                    port,
                    latency_ms: latency,
                    bad_crc_every: bad_crc,
                };
                std::thread::spawn(move || {
                    handle_connection(tcp, &thread_args);
                });
            }
            Err(e) => {
                eprintln!("Accept error: {}", e);
            }
        }
    }
}
