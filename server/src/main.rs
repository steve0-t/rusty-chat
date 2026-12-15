use core::error;
use std::{
    array, clone, collections::HashMap, fs::File, io::{self, ErrorKind::ArgumentListTooLong, Read}, mem::MaybeUninit, net::SocketAddr, ops::{Index, Sub}, process::{Command, exit}, rc::Rc, sync::{Arc, Mutex}, thread, time::Duration, vec,
};

use argon2::{
    Algorithm::Argon2id,
    Argon2, PasswordHash, PasswordHasher, PasswordVerifier,
    password_hash::{PasswordHashString, SaltString, rand_core::OsRng},
};
use futures_channel::mpsc::{UnboundedSender, unbounded};
use rand::RngExt;
use sha2::{Digest, Sha512};
use surrealdb::{
    Surreal,
    engine::{
        any::Any,
        remote::ws::{Client, Ws},
    },
    opt::{EndpointKind::SurrealKv, auth::Root},
    types::{Datetime, Uuid},
};

use tokio::{net::{TcpListener, TcpStream}, time::timeout};
use tokio_rustls::rustls::{
    HandshakeType::ClientHello, crypto::hash::HashAlgorithm::SHA256,
    pki_types::pem::SectionKind::PrivateKey,
};

use futures_util::{future, pin_mut, stream::TryStreamExt, StreamExt};

use surrealdb_types::{RecordId, SurrealValue, Value, uuid};

use anyhow::{Error, Result, anyhow};
use tokio_tungstenite::tungstenite::Message;

#[cfg(test)]
#[path = "../tests/unit/mod.rs"]
mod tests;

#[derive(Debug, SurrealValue)]
pub struct ChannelInsert {
    channel_name: String,
    owner: Option<RecordId>,
    members: Vec<RecordId>,
    created_at: Datetime,
}

#[derive(Debug, SurrealValue)]
pub struct ChannelSelect {
    id: RecordId,
    channel_name: String,
    owner: Option<RecordId>,
    members: Vec<RecordId>,
    created_at: Datetime,
}

#[derive(Debug, SurrealValue)]
pub struct UserInsert {
    username: String,
    password: String,
    created_at: Datetime,
    phone_number: Option<String>,
    email_addr: Option<String>,
}

#[derive(Debug, SurrealValue)]
pub struct UserSelect {
    id: RecordId,
    username: String,
    created_at: Datetime,
    phone_number: Option<String>,
    email_addr: Option<String>,
}

#[derive(Debug, SurrealValue)]
pub struct MessageType {
    sender: RecordId,
    channel: RecordId,
    sent_at: Datetime,
    status: String,
    content: Vec<String>,
}

#[derive(Debug, SurrealValue)]
pub struct SessionSelect {
    user_id: RecordId,
    token_hash: String,
    device_info: String,
    created_at: Datetime,
    expires_at: Datetime,
    last_used_at: Datetime,
    revoked_at: Datetime,
}

#[derive(Debug)]
pub struct AccessToken(String);

pub enum CommandType {
    Quit = 1,
    CreateChannel = 2,
    DisplayChannels = 3,
    OpenChannel = 4,
}

impl TryFrom<u32> for CommandType {
    type Error = ();

    fn try_from(value: u32) -> Result<Self, Self::Error> {
        match value {
            1 => Ok(CommandType::Quit),
            2 => Ok(CommandType::CreateChannel),
            // x if x == CommandType::C as i32 => Ok(CommandType::C),
            _ => Err(()),
        }
    }
}

pub const SERVER_IP: &str = "127.0.0.1:9090";
const DB_ADDR: &str = "ws://localhost:8000";

type Tx = UnboundedSender<Message>;
type PeerMap = Arc<Mutex<HashMap<SocketAddr, Tx>>>;

#[tokio::main]
async fn main() -> Result<()> {
    let db = timeout(
        Duration::from_secs(5),
        surrealdb::engine::any::connect(DB_ADDR),
    )
    .await??;

    db.signin(Root {
        username: "chat_app_owner".to_string(),
        password: "security".to_string(),
    })
    .await?;

    db.use_ns("chat_app").use_db("production").await?;

    let state = PeerMap::new(Mutex::new(HashMap::new()));

    let try_socket = TcpListener::bind(SERVER_IP).await;
    let server = try_socket.expect("Failed to bind");
    println!("Server: Ready! Listening on {SERVER_IP}");

    // Let's spawn the handling of each connection in a separate task.
    while let Ok((stream, addr)) = server.accept().await {
        tokio::spawn(handle_connection(state.clone(), stream, addr));
    }

    Ok(())
}

async fn handle_connection(peer_map: PeerMap, raw_stream: TcpStream, addr: SocketAddr) {
    println!("Incoming TCP connection from: {}", addr);

    let ws_stream = tokio_tungstenite::accept_async(raw_stream)
        .await
        .expect("Error during the websocket handshake occurred");
    println!("WebSocket connection established: {}", addr);

    // Insert the write part of this peer to the peer map.
    let (tx, rx) = unbounded();
    peer_map.lock().unwrap().insert(addr, tx);

    let (outgoing, incoming) = ws_stream.split();

    let broadcast_incoming = incoming.try_for_each(|msg| {
        println!("Received a message from {}: {}", addr, msg.to_text().unwrap());
        let peers = peer_map.lock().unwrap();

        // We want to broadcast the message to everyone except ourselves.
        let broadcast_recipients =
            peers.iter().filter(|(peer_addr, _)| peer_addr != &&addr).map(|(_, ws_sink)| ws_sink);

        for recp in broadcast_recipients {
            recp.unbounded_send(msg.clone()).unwrap();
        }

        future::ok(())
    });

    let receive_from_others = rx.map(Ok).forward(outgoing);

    pin_mut!(broadcast_incoming, receive_from_others);
    future::select(broadcast_incoming, receive_from_others).await;

    println!("{} disconnected", &addr);
    peer_map.lock().unwrap().remove(&addr);
}

async fn try_to_restore_session(
    db: &Surreal<Any>,
    client: &mut websocket::client::sync::Client<TlsStream<TcpStream>>,
) -> Option<AccessToken> {
    match client.recv_message() {
        Ok(token) => {
            let OwnedMessage::Text(token) = token else {
                return None;
            };

            let hashed_token = match hash_token(&token) {
                Some(token) => token,
                None => return None,
            };

            let res = db
                .select::<Option<SessionSelect>>(("sessions", hashed_token))
                .await
                .ok()?;

            if res.is_some() {
                return Some(generate_access_token());
            } else {
                return None;
            }
        }

        Err(e) => {
            println!("Received invalid message: {e:?}");
            return None;
        }
    };
}

fn generate_access_token() -> AccessToken {
    let mut bytes = [0u8; 48];
    rand::fill(&mut bytes);
    AccessToken(hex::encode(bytes))
}

fn hash_token(token: &str) -> Option<String> {
    let binding = Into::<[u8; 64]>::into(Sha512::digest(token.as_bytes()));
    let res = match str::from_utf8(&binding) {
        Ok(res) => res,
        Err(e) => {
            eprintln!("Server: failed to hash token: {e:?}");
            return None;
        }
    };
    Some(res.to_string())
}

async fn client_loop(
    db: &Surreal<Any>,
    client: &mut websocket::client::sync::Client<TlsStream<TcpStream>>,
) -> Result<()> {
    loop {
        match client.recv_message() {
            Ok(msg) => match msg {
                OwnedMessage::Text(text) => todo!("Handle message from client"),

                OwnedMessage::Binary(_items) => todo!(),

                OwnedMessage::Close(close_data) => {
                    if close_data.is_some() {
                        println!("Client closed with: {close_data:?}");
                    }
                    return Ok(());
                }

                OwnedMessage::Ping(_items) => todo!(),

                OwnedMessage::Pong(_items) => todo!(),
            },

            Err(websocket::WebSocketError::NoDataAvailable) => {
                println!("Client disconnected");
                return Ok(());
            }

            Err(e) => {
                println!("Received invalid message: {e:?}");
                return Err(e.into());
            }
        }
    }
}

async fn create_channel(
    db: &Surreal<Any>,
    client: &mut websocket::client::sync::Client<TlsStream<TcpStream>>,
    username: &str,
    members: Vec<RecordId>,
) -> Result<()> {
    send_msg_to_client(&"Name of channel: ".to_string(), client);

    // let mut buf = String::new();
    let Ok(OwnedMessage::Text(channel_name)) = client.recv_message() else {
        return Err(anyhow!("Failed to create channel"));
    };

    // println!("getting user by username");
    let mut user = db
        .query(
            "
                SELECT * FROM users
                WHERE username = $username
            ",
        )
        .bind(("username", username))
        .await?;

    let Some(user) = user.take::<Option<UserSelect>>(0)? else {
        return Err(anyhow!("Failed to retrieve user"));
    };

    match db
        .insert::<Vec<ChannelInsert>>("channels")
        .content(ChannelInsert {
            channel_name: channel_name,
            owner: Some(user.id),
            members: members,
            created_at: Datetime::now(),
        })
        .await
    {
        Ok(_) => Ok(()),
        Err(e) => Err(anyhow!(e)),
    }
}

async fn auth_client(
    db: &Surreal<Any>,
    client: &mut websocket::client::sync::Client<TlsStream<TcpStream>>,
) -> Option<String> {
    let method = client.recv_message().ok()?;
    let OwnedMessage::Text(method) = method else {
        return None;
    };

    None
    // match method.parse::<u32>() {
    //     Ok(method) => {
    //         if method == 1 {
    //             log_in(db, client).await
    //         } else if method == 2 {
    //             register(db, client).await
    //         } else {
    //             return None;
    //         }
    //     }
    //     Err(e) => {
    //         eprintln!("User chose invalid method: {e:?}");
    //         send_msg_to_client(&"Invalid method, aborting.".to_string(), client);
    //         return None;
    //     }
    // }
}

async fn display_channels(db: &Surreal<Any>, username: &str) -> Option<Vec<ChannelSelect>> {
    match get_user::<UserSelect>(username, db).await {
        Some(user) => {
            let mut res = db
                .query(
                    "
                        SELECT * FROM channels
                        WHERE members CONTAINS $user;
                    ",
                )
                .bind(("user", user.id))
                .await
                .ok()?;
            let channels: Vec<ChannelSelect> = res.take(0).ok()?;
            return Some(channels);
        }
        None => None,
    }
}

async fn open_channel(which: RecordId, db: &Surreal<Any>) -> Result<Vec<MessageType>> {
    let mut msgs = db
        .query(
            "
                SELECT * FROM messages
                WHERE channel = $channel
            ",
        )
        .bind(("channel", which))
        .await?;
    let res = msgs.take::<Vec<MessageType>>(0)?;
    return Ok(res);
}

async fn get_user<T>(username: &str, db: &Surreal<Any>) -> Option<T>
where
    T: SurrealValue,
{
    let user = db
        .query(
            "
                SELECT * FROM users
                WHERE username = $username
            ",
        )
        .bind(("username", username));

    let user = user.await.ok()?.take::<Option<T>>(0).ok()?;
    return user;
}

fn send_msg_to_client(
    msg: &str,
    client: &mut websocket::client::sync::Client<TlsStream<TcpStream>>,
) {
    let _ = client.send_message(&Message::text(msg));
}

// fn get_input_from_user<const N: usize>(
//     client: &mut websocket::client::sync::Client<TlsStream<TcpStream>>,
//     input_prompts: [&str; N],
// ) -> Result<[OwnedMessage; N]> {
//     let mut ret: Vec<OwnedMessage> = Vec::with_capacity(N);

//     for i in 0..input_prompts.len() {
//         send_msg_to_client(input_prompts[i], client);
//         ret.push(client.recv_message()?);
//     }

//     Ok(ret
//         .try_into()
//         .map_err(|_| anyhow!("Error: could not convert to array"))
//         .unwrap())
// }

async fn log_in() -> Option<String> {
    // let (OwnedMessage::Text(username), OwnedMessage::Text(pswd)) = (username, pswd) else {
    //     return None;
    // };

    // // println!("{username} {pswd}");
    // // println!("getting user by username");

    // // let user = get_user::<UserInsert>(&username, db).await;

    // // println!("verifying user");
    // if let Some(user) = user {
    //     let Ok(pswd_hash) = PasswordHash::new(&user.password) else {
    //         return None;
    //     };

    //     let argon2 = Argon2::default();

    //     match argon2.verify_password(&pswd.into_bytes(), &pswd_hash) {
    //         Ok(_) => Some(user.username),
    //         Err(e) => {
    //             eprintln!("Failed to verify user: {e:?}");
    //             None
    //         }
    //     }
    // } else {
    //     eprintln!("Server: failed to fetch user");
    //     None
    // }
    None
}

async fn register() -> Option<String> {
    // let (OwnedMessage::Text(username), OwnedMessage::Text(pswd), OwnedMessage::Text(repeat_pswd)) =
    //     (username, pswd, repeat_pswd)
    // else {
    //     return None;
    // };

    // if pswd.len() != repeat_pswd.len() || pswd != repeat_pswd {
    //     send_msg_to_client(&"Entered passwords do not match".to_string(), client);
    //     return None;
    // }

    // // let user = get_user::<UserSelect>(&username, db).await;

    // match user {
    //     Some(_) => {
    //         let _ = send_msg_to_client(&"User '{username}' already exists".to_string(), client);
    //         return None;
    //     }
    //     None => {}
    // };

    // send_msg_to_client(&"Enter phone number (optional): ".to_string(), client);
    // let phone_number = match client.recv_message().ok()? {
    //     OwnedMessage::Text(text) => Some(text),
    //     _ => None,
    // };

    // send_msg_to_client(&"Enter email address (optional): ".to_string(), client);
    // let email_addr = match client.recv_message().ok()? {
    //     OwnedMessage::Text(text) => Some(text),
    //     _ => None,
    // };

    // let salt = SaltString::generate(&mut OsRng);

    // let argon2 = Argon2::default();

    // let hashed_pass = argon2
    //     .hash_password(&pswd.into_bytes(), &salt)
    //     .ok()?
    //     .to_string();

    // match db
    //     .insert::<Option<UserSelect>>(("users", Uuid::new_v7()))
    //     .content(UserInsert {
    //         username: username,
    //         password: hashed_pass,
    //         created_at: Datetime::now(),
    //         phone_number: phone_number,
    //         email_addr: email_addr,
    //     })
    //     .await
    // {
    //     Ok(user) => user.map(|u| u.username),

    //     Err(e) => {
    //         eprintln!("Failed to register user: {e:?}");
    //         None
    //     }
    // }
    None
}
