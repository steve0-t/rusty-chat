use std::{
    collections::HashMap, fs::File, io::{self, BufRead, Read}, process::exit, sync::Arc, thread::{self}, time::Duration,
};

use anyhow::{Result, anyhow};

use futures_util::{
    SinkExt, StreamExt,
    stream::{SplitSink, SplitStream},
};
use ratatui::{Terminal, backend::CrosstermBackend};
use secret_service::SecretService;
use surrealdb::{Surreal, engine::any::Any};
use tokio::{
    net::TcpStream,
    sync::mpsc::{Receiver, Sender, channel},
    task::JoinHandle,
    time::timeout,
};
use tokio_rustls::rustls::{
    ClientConfig, RootCertStore,
    pki_types::{CertificateDer, pem::PemObject},
};

use tokio_tungstenite::{
    Connector, MaybeTlsStream, WebSocketStream, tungstenite::{Message, Utf8Bytes},
};
use tokio_util::sync::CancellationToken;

use client::{
    app::{self, AppCommand, ConnectionStatus, LoginField, LoginState, MainState, Screen}, app_event::{AppEvent, EventHandler}, tui::Tui, update,
};

use serde::Deserialize;

pub const SERVER_IP: &str = "wss://127.0.0.1:9090";

type ReadHandle = JoinHandle<()>;
type WriteHandle = JoinHandle<()>;

pub enum RequestData {
    Username = 1,
}

enum NetworkingMessages {
    FailedToConnect = 1,
    FailedToSendAuth = 2,
    FailedToReceiveMessage = 3,
}

#[derive(Debug, Deserialize)]
enum NetworkCommand {
    LogIn { username: String, pswd: String },
}

// impl TryFrom<isize> for NetworkingMessages {
//     fn try_from(value: isize) -> Result<Self, Self::Error> {
//         match value {
//             1 => Ok(Self::FailedToConnect),
//             _ => Err("Failed to convert value".to_string()),
//         }
//     }
//     type Error = String;
// }

#[tokio::main]
async fn main() -> Result<()> {
    // let session_token = get_session_token().await;

    // let access_token = match get_session_token().await {
    //     Some(session_token) => restore_session(session_token, &mut write, &mut read).await?,
    //     None => request_session(&mut write).await?,
    // };

    // connect to db service
    let db = timeout(
        Duration::from_secs(5),
        surrealdb::engine::any::connect("ws://localhost:8000"),
    )
    .await??;

    // create app instance
    let mut app = app::App::new();

    let (sender, mut receiver) = channel::<NetworkingMessages>(5);
    let (sx_client, mut rx_client) = channel::<NetworkCommand>(5);
    let networking_thread = thread::spawn(|| {
        networking_runtime(sender, rx_client);
    });
    app.connection = app::ConnectionStatus::Connected;

    // initialize the terminal user interface.
    let backend = CrosstermBackend::new(std::io::stderr());
    let terminal = Terminal::new(backend)?;
    let events = EventHandler::new(250);
    let mut tui = Tui::new(terminal, events);
    tui.enter()?;

    // try to get last logged user
    // if some, use their db
    // else auth user
    match get_last_logged_user() {
        Some(user) => {
            db.use_ns("chat_app_local").use_db(user.as_str()).await?;
            app.screen = app::Screen::Main(MainState {
                input: String::with_capacity(256),
            });
            // app.username = user;
        }

        None => {
            // app.app_state = app::AppState::LogIn;
            app.screen = app::Screen::LogIn(LoginState {
                username: String::with_capacity(128),
                password: String::with_capacity(128),
                focused_field: LoginField::Username,
                show_password: false,
                message: None,
            });
        }
    };

    // start the main loop.
    while !app.should_quit {
        poll_networking_messages(&mut receiver, &mut app);

        // Render the user interface.
        tui.draw(&mut app)?;

        // Handle events.
        match tui.events.next()? {
            AppEvent::Tick => {}

            AppEvent::Key(key_event) => {
                if let Some(app_cmd) = update::update(&mut app, key_event) {
                    match app_cmd {
                        app::AppCommand::LogIn => {
                            let app::Screen::LogIn(login_state) = &app.screen else {
                                continue;
                            };

                            let net_cmd = NetworkCommand::LogIn {
                                username: login_state.username.clone(),
                                pswd: login_state.password.clone(),
                            };

                            if sx_client.send(net_cmd).await.is_err() {
                                app.connection = ConnectionStatus::Disconnected;
                                continue;
                            }

                            // let config: Result<Config, _> = serde_saphyr::from_str(yaml_input);

                            // match app.screen {
                            //     app::Screen::LogIn(ref login_state) => {
                            //         let net_cmd = NetworkCommand::LogIn {
                            //             username: login_state.username.clone(),
                            //             pswd: login_state.password.clone(),
                            //         };

                            //         if sx_client.send(net_cmd).await.is_err() {
                            //             app.connection = ConnectionStatus::Disconnected;
                            //         }
                            //     }
                            //     _ => {}
                            // };
                            ()
                        }
                    }
                }
            }

            AppEvent::Mouse(_) => {}

            AppEvent::Resize(new_x, new_y) => {}
        };
    }

    // exit the user interface.
    tui.exit()?;
    Ok(())
}

/// loop for networking thread
#[tokio::main]
async fn networking_runtime(
    sender: Sender<NetworkingMessages>,
    mut receiver: Receiver<NetworkCommand>,
) {
    let certs: Vec<_> = match CertificateDer::pem_file_iter("certs/rootCA.pem") {
        Ok(bf) => bf.collect(),
        Err(e) => {
            eprintln!("Could not parse certificate file: {e:?}");
            exit(1);
        }
    };
        // .collect();

    let mut root_cert_store = RootCertStore::empty();

    for cert in certs {
        match cert {
            Ok(cert) => {
                match root_cert_store.add(cert) {
                    Ok(()) => (),
                    Err(e) => {
                        eprintln!("Failed to add certificate to store: {e:?}");
                    }
                };
            }
            Err(e) => {
                eprintln!("Failed to add certificate: {e:?}");
            }
        }
    }

    let config = ClientConfig::builder()
        .with_root_certificates(root_cert_store)
        .with_no_client_auth();

    let connector = tokio_tungstenite::Connector::Rustls(Arc::new(config));

    let mut read_buf = String::with_capacity(512);
    let mut write_buf = String::with_capacity(512);

    let Ok(ws_stream) = establish_ws_connection(connector).await else {
        let _ = sender.send(NetworkingMessages::FailedToConnect).await;
        return;
    };

    let (mut s_sx, mut s_rx) = ws_stream.split();

    loop {
        tokio::select! {
            Some(cmd) = receiver.recv() => {
                match cmd {
                    NetworkCommand::LogIn { username, pswd } => todo!("Handle login"),
                };
            }

            Some(res) = s_rx.next() => {
                let Ok(res) = res else {
                    let _ = sender.send(NetworkingMessages::FailedToReceiveMessage).await;
                    continue;
                };

                match res {
                    Message::Text(utf8_bytes) => todo!(),
                    Message::Binary(bytes) => todo!(),
                    Message::Ping(bytes) => todo!(),
                    Message::Pong(bytes) => todo!(),
                    Message::Close(close_frame) => {
                        let _ = sender.send(NetworkingMessages::FailedToConnect).await;
                        continue;
                    }
                    Message::Frame(frame) => todo!(),
                }
            }
        }

        tokio::time::sleep(Duration::from_millis(1500)).await;
    }
}

/// TODO write description
async fn establish_ws_connection(
    connector: Connector,
) -> Result<WebSocketStream<MaybeTlsStream<TcpStream>>> {
    // let (ws_stream, _response) =
    let (ws_stream, _resp) =
        tokio_tungstenite::connect_async_tls_with_config(SERVER_IP, None, false, Some(connector))
            .await?;

    Ok(ws_stream)
}

async fn get_session_token() -> Option<Vec<u8>> {
    let ss = match SecretService::connect(secret_service::EncryptionType::Dh).await {
        Ok(res) => res,
        Err(secret_service::Error::Unavailable) => {
            eprintln!("No secret service found");
            return None;
        }
        Err(e) => {
            eprintln!("Failed to retrieve session token: {e:?}");
            return None;
        }
    };

    // let collection = ss.get_default_collection().await?;

    let search_items = ss
        .search_items(HashMap::from([("app", "chat_app"), ("key", "session_key")]))
        .await
        .ok()?;

    let session_token = match search_items.unlocked.first() {
        Some(item) => item,
        None => {
            let locked_item = search_items
                .locked
                .first()
                .expect("Search didn't return any items!");
            locked_item.unlock().await.unwrap();
            locked_item
        }
    };
    session_token.get_secret().await.ok()
}

async fn restore_session(
    token: Vec<u8>,
    write_sink: &mut SplitSink<WebSocketStream<MaybeTlsStream<TcpStream>>, Message>,
    _read_sink: &mut SplitStream<WebSocketStream<MaybeTlsStream<TcpStream>>>,
) -> Result<()> {
    match write_sink
        .send(Message::text(Utf8Bytes::try_from(token)?))
        .await
    {
        Ok(_) => {}

        Err(e) => {
            eprintln!("Client: {e}");
            return Err(e.into());
        }
    }

    Ok(())
}

async fn request_session(
    _write_sink: &mut SplitSink<WebSocketStream<MaybeTlsStream<TcpStream>>, Message>,
) -> Result<()> {
    Ok(())
}

// async fn sync_channels() -> Option<Vec<ChannelSelect>> {}

fn get_last_logged_user() -> Option<String> {
    read_last_logged_user("users/last_logged_in")
}

fn read_last_logged_user(path: impl AsRef<std::path::Path>) -> Option<String> {
    let mut file = match File::open(path) {
        Ok(res) => res,
        Err(_e) => return None,
    };

    let mut user = String::with_capacity(256 as usize);
    file.read_to_string(&mut user).ok()?;

    Some(user)
}

fn poll_networking_messages(receiver: &mut Receiver<NetworkingMessages>, app: &mut app::App) {
    match receiver.try_recv() {
        Ok(value) => match value {
            NetworkingMessages::FailedToConnect => app.connection = ConnectionStatus::Disconnected,
            NetworkingMessages::FailedToSendAuth => todo!(),
            NetworkingMessages::FailedToReceiveMessage => {
            }
        },

        Err(tokio::sync::mpsc::error::TryRecvError::Empty) => {}
        Err(tokio::sync::mpsc::error::TryRecvError::Disconnected) => {
            todo!("Handle `Err(Disconnected)`");
            // todo!("Hande TryRecvError::Disconnected")
        }
    };
}

#[cfg(test)]
#[path = "../tests/unit/networking.rs"]
mod networking_tests;

#[cfg(test)]
#[path = "../tests/unit/session_files.rs"]
mod session_file_tests;
