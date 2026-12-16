use std::{ops::DerefMut, thread::sleep, time::Duration};

use ratatui::{
    Frame, layout::{self, Alignment, Constraint, Layout, Rect, Spacing}, style::{
        Color::{self, Gray, LightRed, Yellow}, Style, Stylize,
    }, text::{Line, Text}, widgets::{Block, BorderType, Borders, Clear, GraphType::Area, Padding, Paragraph, canvas::Label},
};

use anyhow::Result;

use crate::app::{App, ConnectionStatus, LoginField, LoginState, MainField, MainState, Screen};

const CONN_STAT_CONNECTED: &str = "Connected";
const CONN_STAT_DISCONNECTED: &str = "Disconnected";
const CONN_STAT_CONNECTING: &str = "Connecting";

pub fn render_status_bar(frame: &mut Frame, status_area: Rect, app: &App) {
    let color = match app.connection {
        ConnectionStatus::Connected => Color::White,
        ConnectionStatus::Disconnected => Color::Red,
        ConnectionStatus::Connecting => Color::Yellow,
    };

    let block = Block::bordered().border_style(color);

    let text = match app.connection {
        ConnectionStatus::Connected => CONN_STAT_CONNECTED,
        ConnectionStatus::Disconnected => CONN_STAT_DISCONNECTED,
        ConnectionStatus::Connecting => CONN_STAT_CONNECTING,
    };

    let para = Paragraph::new(text).block(block).alignment(layout::HorizontalAlignment::Center).style(color);
    frame.render_widget(para, status_area);
}

// pub fn render_testing_screen(frame: &mut Frame, content_area: Rect) {
//     let block = Block::bordered();
//     frame.render_widget(block, content_area);
// }

pub fn render_loading_screen(frame: &mut Frame, area: Rect) {
    frame.render_widget(Clear, area);
    let block = Block::bordered();
    let p = Paragraph::new("Loading...").block(block).alignment(Alignment::Center);
    frame.render_widget(p, area);
}

pub fn render_login_screen(frame: &mut Frame, state: &LoginState, area: Rect) {
    // let centered_area = frame
    //     .area()
    //     .centered(Constraint::Length(1), Constraint::Percentage(20));

    let centered_chunks =
        Layout::vertical([Constraint::Percentage(80), Constraint::Percentage(20)])
            .split(frame.area());
    frame.render_widget(Clear, area);

    let instructions = Line::from(vec![
        " Change focus ".into(),
        "<Tab>".yellow().bold(),
        " Show password ".into(),
        "<Space>".yellow().bold(),
        " Submit ".into(),
        "<Enter>".green().bold(),
        " Quit ".into(),
        "<Esc> ".red().bold(),
    ])
    .centered();

    frame.render_widget(instructions, centered_chunks[1]);

    let title = Line::from(" Log in ".bold());
    let popup_block = Block::bordered().title_top(title.centered());

    let inner_area = popup_block.inner(centered_chunks[0]);
    let chunks = Layout::vertical([Constraint::Percentage(50), Constraint::Percentage(50)])
        .split(inner_area);

    // let username_box_width = chunks[0].width as usize;
    // let username_to_render = if state.username.len() > username_box_width - 3 {
    //     let index = state.username.len() - (username_box_width - 3);
    //     state
    //         .username
    //         .get(index..)
    //         .map_or(state.username.as_str(), |res| res)
    //     // .unwrap_or(state.username.as_str())
    // } else {
    //     state.username.as_str()
    // };

    let username_to_render = state.username.as_str();

    // let available_wdith = chunks[0].inner();
    // let username_to_render = state.username.get(i);

    let actual_username = Paragraph::new(username_to_render).block(match state.focused_field {
        LoginField::Username => Block::bordered().title("Username").border_style(Yellow),
        LoginField::Password => Block::bordered().title("Username").border_style(Gray),
    });

    frame.render_widget(actual_username, chunks[0]);


    // let pswd_to_render = match state.show_password {
    //     true => {
    //         let pswd_box_width = chunks[1].width as usize;
    //         let res = if state.password.len() > pswd_box_width - 3 {
    //             let index = state.password.len() - (pswd_box_width - 3);
    //             state
    //                 .password
    //                 .get(index..)
    //                 .map_or(state.password.as_str(), |res| res)
    //             // .unwrap_or(state.username.as_str())
    //         } else {
    //             state.password.as_str()
    //         };
    //         res
    //     }
    //     false => {
    //         let res = &"*".repeat(state.password.len());
    //         // res.as_str()
    //         &res.to_string()
    //     }
    // };

    let pswd_to_render = match state.show_password {
        true => {
            state.password.as_str()
        }
        false => {
            let res = &"*".repeat(state.password.len());
            // res.as_str()
            &res.to_string()
        }
    };

    let actual_password = Paragraph::new(pswd_to_render).block(match state.focused_field {
        LoginField::Username => Block::bordered().title("Password").border_style(Gray),
        LoginField::Password => Block::bordered().title("Password").border_style(Yellow),
    });

    frame.render_widget(actual_password, chunks[1]);

    // render the input field container
    frame.render_widget(popup_block, centered_chunks[0]);

    if state.message.is_some() {
        let msg = Text::raw(state.message.unwrap());

        let width = (msg.width() + 4) as u16;
        let height = (msg.height() + 2) as u16;

        let popup_block = Block::bordered().title("Warning").title_alignment(Alignment::Center).border_style(LightRed);

        let centered_area = area.centered(Constraint::Length(width), Constraint::Length(height));
        let paragraph = Paragraph::new(msg).block(popup_block).alignment(Alignment::Center);

        // clears out any background in the area before rendering the popup
        frame.render_widget(Clear, centered_area);
        frame.render_widget(paragraph, centered_area);
    }


    // let paragraph = Paragraph::new("Password").block(popup_block);
    // frame.render_widget(paragraph, centered_area);

    // another solution is to use the inner area of the block
    // let inner_area = popup_block.inner(centered_area);
    // frame.render_widget(your_widget, inner_area);
}

pub fn render_main_screen(frame: &mut Frame,state: &MainState, area: Rect) {
    let layout = Layout::horizontal([
        Constraint::Percentage(25),
        Constraint::Percentage(60),
        Constraint::Percentage(15),
    ])
    .split(area);

    render_left_chunks(state, frame, layout[0]);

    render_center_chunks(state, frame, layout[1]);

    let emojis = Block::bordered().title("<Emojis>");
    frame.render_widget(emojis, layout[2]);

    // if !state.connection_available {
    //     render_connection_unavailable(frame);
    // }

    // let text = Text::from(Line::from(app.in_buf.as_str()));
    // frame.render_widget(text, frame.area());
}

fn render_center_chunks(state: &MainState, frame: &mut Frame, area: Rect) -> Result<()> {
    let layout = Layout::vertical([
        Constraint::Max(50),
        Constraint::Min(3),
    ])
    .split(area);

    let mut prompt_block = Block::bordered().border_style(Color::Gray);
    // if state.focused_field == MainField::Prompt {
    if let MainField::Prompt = state.focused_field {
        prompt_block = prompt_block.border_style(Color::Yellow);
    }

    let prompt_text = if state.input.is_empty() { "Write a message..." } else { state.input.as_str() };
    let prompt_color = if state.input.is_empty() { Color::DarkGray } else { Color::Gray };
    let prompt = Paragraph::new(prompt_text).block(prompt_block).fg(prompt_color);
    frame.render_widget(prompt, layout[1]);

    let curr_chat = Block::bordered().title("<Name of chat>");
    frame.render_widget(curr_chat, layout[0]);

    Ok(())
}

fn render_left_chunks(state: &MainState, frame: &mut Frame, area: Rect) -> Result<()> {
    let chunks = Layout::vertical([Constraint::Min(4), Constraint::Percentage(95)])
        .split(area);

    render_user(state, frame, chunks[0]);

    let chats = Block::bordered().title("Chats");
    frame.render_widget(chats, chunks[1]);
    Ok(())
}

fn render_user(state: &MainState, frame: &mut Frame, rect: Rect) {
    let block = Block::bordered();
    let username_text = format!("Logged in as {}", "lol");
    let username = Paragraph::new(username_text).block(block);
    frame.render_widget(username, rect);
}

// pub fn render_input_screen(fields: [&str; N]) {}

// fn render_box_with_fields(app: &mut App, frame: &mut Frame) {
//     frame.render_widget(Clear, frame.area());

//     let mut title = "Input".to_string();
//     if !app.log_in && app.register {
//         title = "Register".to_string();
//     } else if app.log_in && !app.register {
//         title = "Log in".to_string()
//     }

//     let input_block = Block::bordered().title(title);
//     frame.render_widget(input_block, frame.area());
// }

// fn draw_first_tab(frame: &mut Frame, app: &mut App, area: Rect) {
//     let chats = Block::bordered().title("Chats");
//     frame.render_widget(chats, area);

//     let curr_chat = Block::bordered().title("<Name of chat>");
// }

fn render_connection_unavailable(frame: &mut Frame) {}
