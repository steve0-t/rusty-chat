use anyhow::anyhow;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use anyhow::Result;

use crate::app::{App, AppCommand, LoginField, LoginState, MainState, Screen, MainField};

const USERNAME_TOO_LONG: &str = "Username is too long";
const PASSWORD_TOO_LONG: &str = "Password is too long";
const USERNAME_PASSWORD_TOO_LONG: &str = "Username and password are too long";
const NO_PASSWORD_PROVIDED: &str = "No password was provided";
const NO_USERNAME_PROVIDED: &str = "No username was provided";
const NOTHING_PROVIDED: &str = "You haven't entered anything!";

pub fn update(app: &mut App, key_event: KeyEvent) -> Option<AppCommand> {
    match key_event.code {
        KeyCode::Esc => app.should_quit = true,

        KeyCode::Char('c') | KeyCode::Char('C') if key_event.modifiers == KeyModifiers::CONTROL => {
            app.should_quit = true
        }

        _ => {
            match &mut app.screen {
                Screen::Loading => {}

                Screen::LogIn(login_state) => {
                    if let Some(app_cmd) = handle_login_key_event(login_state, key_event) {
                        return Some(app_cmd);
                    }
                }

                Screen::Main(main_state) => {
                    if let Some(app_cmd) = handle_main_key_event(main_state, key_event) {
                        return Some(app_cmd);
                    }
                }
            };
        }
    };
    None
}

fn handle_main_key_event(state: &mut MainState, key_event: KeyEvent) -> Option<AppCommand> {
    match key_event.code {
        KeyCode::Tab => {
            state.focused_field = MainField::Prompt;
        }

        KeyCode::Char(to_process) => {
            if let MainField::Prompt = state.focused_field {
                if state.input.len() < state.input.capacity() {
                    state.input.push(to_process);
                }
            }
        }

        KeyCode::Backspace => {
            if let MainField::Prompt = state.focused_field {
                state.input.pop();
            }
        }

        _ => {}
    };
    None
}

fn handle_login_key_event(state: &mut LoginState, key_event: KeyEvent) -> Option<AppCommand> {
    state.message = None;

    if state.username.len() > state.username.capacity() {
        state.message = Some(USERNAME_TOO_LONG);
   }

    if state.password.len() > state.password.capacity() {
        state.message = Some(PASSWORD_TOO_LONG)
    }

    if state.password.len() > state.password.capacity()
    && state.username.len() > state.username.capacity() {
        state.message = Some(USERNAME_PASSWORD_TOO_LONG)
    }

    match key_event.code {
        KeyCode::Tab => {
            match state.focused_field {
                LoginField::Username => state.focused_field = LoginField::Password,
                LoginField::Password => state.focused_field = LoginField::Username,
            };
        }

        KeyCode::Backspace => {
            match state.focused_field {
                LoginField::Username => state.username.pop(),
                LoginField::Password => state.password.pop(),
            };
        }

        KeyCode::Char(' ') => state.show_password = !state.show_password,

        KeyCode::Char(to_process) => {
            match state.focused_field {
                LoginField::Username => {
                    if state.username.len() < state.username.capacity() {
                        state.username.push(to_process);
                    }
                }

                LoginField::Password => {
                    if state.password.len() < state.password.capacity() {
                        state.password.push(to_process);
                    }
                }
            };
        }

        KeyCode::Enter => match process_input(state) {
            Ok(_) => return Some(AppCommand::LogIn),
            Err(_) => {}
        },

        _ => {}
    };
    None
}

fn process_input(state: &mut LoginState) -> Result<()> {
    // println!("Entered pressed");
    if state.username.is_empty() && state.password.is_empty() {
        // println!("NOTHING_PROVIDED");
        state.message = Some(NOTHING_PROVIDED);
    } else if !state.username.is_empty() && state.password.is_empty() {
        // println!("NO_PASSWORD_PROVIDED");
        state.message = Some(NO_PASSWORD_PROVIDED);
    } else if state.username.is_empty() && !state.password.is_empty() {
        // println!("NO_USERNAME_PROVIDED");
        state.message = Some(NO_USERNAME_PROVIDED);
    } else {
        return Ok(());
    }
    Err(anyhow!(""))
}
