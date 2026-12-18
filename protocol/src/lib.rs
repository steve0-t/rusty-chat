use std::time::Duration;

use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum ClientMessage {
    LoginInfo {
        username: String,
        password: String,
    },

    RestoreSession { token: String, },
    CreateChannel { name: String, },
    JoinChannel { channel_id: String, },
    SendMessage { channel_id: String, content: String, },
    Logout,
}


#[derive(Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum ServerMessage {
    LoginSucces { token: String, },
    ChannelCreated { channel_id: String, name: String, },
    // ListChannels { channels: Vec<Channel>, },
    MessageReceived {
        channel_id: String,
        sender: String,
        content: String,
        timestamp: Duration,
    },
    ErrorMsg { message: String, },
}
