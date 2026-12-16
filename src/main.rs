mod config;
mod display;
mod gemini;
mod input;
mod ui;

use anyhow::Result;
use config::Config;
use display::{Canvas, Fonts, KoboFramebuffer, RefreshMode, KOBO_DEFAULT_HEIGHT, KOBO_DEFAULT_WIDTH};
use gemini::{ChatMessage, GeminiClient, Role};
use input::{TouchEvent, TouchInput};
use std::io::{self, BufRead, Write};
use std::path::PathBuf;
use ui::{ChatUiState, UiAction, INPUT_HEIGHT, KEYBOARD_HEIGHT};

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let sim_mode = args.iter().any(|a| a == "--sim");
    let cli_mode = args.iter().any(|a| a == "--cli");

    let (cfg, cfg_path) = Config::load()?;
    if cfg_path.is_none() && !cfg.api_key.is_empty() {
        // Using env var
    } else if cfg_path.is_none() {
        let target = if std::path::Path::new("/mnt/onboard/.adds").exists() {
            PathBuf::from("/mnt/onboard/.adds/kobo-gemini/config.json")
        } else {
            PathBuf::from("config.json")
        };
        let _ = Config::write_template(&target);
    }

    let client = GeminiClient::new(cfg.clone());

    if cli_mode {
        return run_cli(&client);
    }

    if sim_mode {
        let out_path = args
            .iter()
            .skip_while(|a| *a != "--sim")
            .nth(1)
            .map(|s| s.as_str())
            .unwrap_or("preview.pgm");
        return run_simulator(&client, out_path);
    }

    run_kobo(&client)
}

fn run_simulator(client: &GeminiClient, out_path: &str) -> Result<()> {
    let fonts = Fonts::load_embedded()?;
    let mut canvas = Canvas::new(KOBO_DEFAULT_WIDTH, KOBO_DEFAULT_HEIGHT);
    let mut ui = ChatUiState::default();
    ui.input_text = "Summarize Dune in 3 bullets".to_string();

    let messages = vec![
        ChatMessage {
            role: Role::User,
            text: "Hey Gemini! Can you recommend a sci-fi book to read on my Kobo?".into(),
        },
        ChatMessage {
            role: Role::Model,
            text: "Try \"Project Hail Mary\" by Andy Weir — fast-paced, clever problem-solving, and very readable on E-Ink. If you want something more literary, \"The Left Hand of Darkness\" by Ursula K. Le Guin is a classic.".into(),
        },
    ];

    ui.render(&mut canvas, &fonts, client.model(), &messages);
    canvas.save_pgm(out_path)?;
    println!("Rendered Kobo Elipsa 2E preview ({}x{}) to {}", canvas.width, canvas.height, out_path);
    Ok(())
}

fn run_cli(client: &GeminiClient) -> Result<()> {
    println!("Kobo Gemini CLI mode (model: {})", client.model());
    if !client.has_api_key() {
        println!("Warning: No API key configured. Set GEMINI_API_KEY or edit config.json.");
    }
    let mut history: Vec<ChatMessage> = Vec::new();
    let stdin = io::stdin();
    loop {
        print!("\nYou> ");
        io::stdout().flush()?;
        let mut line = String::new();
        if stdin.lock().read_line(&mut line)? == 0 {
            break;
        }
        let prompt = line.trim();
        if prompt.is_empty() {
            continue;
        }
        if prompt == "/exit" || prompt == "/quit" {
            break;
        }
        history.push(ChatMessage {
            role: Role::User,
            text: prompt.to_string(),
        });
        match client.send_chat(&history) {
            Ok(reply) => {
                println!("\nGemini> {}", reply);
                history.push(ChatMessage {
                    role: Role::Model,
                    text: reply,
                });
            }
            Err(e) => {
                history.pop();
                eprintln!("Error: {}", e);
            }
        }
    }
    Ok(())
}

fn run_kobo(client: &GeminiClient) -> Result<()> {
    let fonts = Fonts::load_embedded()?;
    let mut fb = KoboFramebuffer::open("/dev/fb0")?;
    let mut touch = TouchInput::open_auto(fb.width as i32, fb.height as i32, fb.rotate)?;
    let mut canvas = Canvas::new(fb.width, fb.height);
    let mut ui = ChatUiState::default();

    let mut messages = vec![ChatMessage {
        role: Role::Notice,
        text: if client.has_api_key() {
            format!(
                "Ready! Connected to {}.\nTap the keyboard below to start chatting, or swipe up/down to scroll.",
                client.model()
            )
        } else {
            "API key missing!\nConnect your Kobo via USB and add your Gemini API key to:\n.adds/kobo-gemini/config.json".to_string()
        },
    }];

    ui.render(&mut canvas, &fonts, client.model(), &messages);
    fb.flush(&canvas, 0, 0, fb.width, fb.height, RefreshMode::Full)?;

    loop {
        match touch.next_event()? {
            TouchEvent::SleepRequested => {
                fb.restore_saved()?;
                break;
            }
            TouchEvent::WakeRedraw => {
                ui.render(&mut canvas, &fonts, client.model(), &messages);
                fb.flush(&canvas, 0, 0, fb.width, fb.height, RefreshMode::Full)?;
            }
            TouchEvent::SwipeVertical { start_y, end_x, end_y, dy } => {
                let kb_top = fb.height as i32 - if ui.show_keyboard { KEYBOARD_HEIGHT } else { 0 } - INPUT_HEIGHT;
                if start_y >= ui::HEADER_HEIGHT && start_y < kb_top {
                    // Swipe down (dy > 0) scrolls up into older messages
                    ui.scroll_offset = (ui.scroll_offset + dy).max(0);
                    ui.render(&mut canvas, &fonts, client.model(), &messages);
                    fb.flush(&canvas, 0, 0, fb.width, fb.height, RefreshMode::Quality)?;
                } else {
                    // Treat slight finger slide on keyboard/header as a tap
                    let action = ui.handle_tap(end_x, end_y);
                    handle_ui_action(
                        action,
                        &mut ui,
                        &mut canvas,
                        &fonts,
                        client,
                        &mut messages,
                        &mut fb,
                    )?;
                }
            }
            TouchEvent::Tap { x, y } => {
                let action = ui.handle_tap(x, y);
                if handle_ui_action(
                    action,
                    &mut ui,
                    &mut canvas,
                    &fonts,
                    client,
                    &mut messages,
                    &mut fb,
                )? {
                    break;
                }
            }
        }
    }

    Ok(())
}

fn handle_ui_action(
    action: UiAction,
    ui: &mut ChatUiState,
    canvas: &mut Canvas,
    fonts: &Fonts,
    client: &GeminiClient,
    messages: &mut Vec<ChatMessage>,
    fb: &mut KoboFramebuffer,
) -> Result<bool> {
    match action {
        UiAction::None => {}
        UiAction::Exit => {
            fb.restore_saved()?;
            return Ok(true);
        }
        UiAction::FullRefresh => {
            ui.render(canvas, fonts, client.model(), messages);
            fb.flush(canvas, 0, 0, fb.width, fb.height, RefreshMode::Full)?;
        }
        UiAction::ClearChat => {
            messages.truncate(1);
            ui.scroll_offset = 0;
            ui.status_line = None;
            ui.render(canvas, fonts, client.model(), messages);
            fb.flush(canvas, 0, 0, fb.width, fb.height, RefreshMode::Full)?;
        }
        UiAction::ScrollUp => {
            ui.scroll_offset += 350;
            ui.render(canvas, fonts, client.model(), messages);
            fb.flush(canvas, 0, 0, fb.width, fb.height, RefreshMode::Quality)?;
        }
        UiAction::ScrollDown => {
            ui.scroll_offset = (ui.scroll_offset - 350).max(0);
            ui.render(canvas, fonts, client.model(), messages);
            fb.flush(canvas, 0, 0, fb.width, fb.height, RefreshMode::Quality)?;
        }
        UiAction::KeyChar(c) => {
            ui.input_text.push(c);
            if ui.shift && !ui.symbols && c.is_ascii_alphabetic() {
                ui.shift = false;
            }
            render_keyboard_and_input(ui, canvas, fonts, client, messages, fb)?;
        }
        UiAction::Space => {
            ui.input_text.push(' ');
            render_keyboard_and_input(ui, canvas, fonts, client, messages, fb)?;
        }
        UiAction::Backspace => {
            ui.input_text.pop();
            render_keyboard_and_input(ui, canvas, fonts, client, messages, fb)?;
        }
        UiAction::ToggleShift => {
            ui.shift = !ui.shift;
            render_keyboard_and_input(ui, canvas, fonts, client, messages, fb)?;
        }
        UiAction::ToggleSymbols => {
            ui.symbols = !ui.symbols;
            render_keyboard_and_input(ui, canvas, fonts, client, messages, fb)?;
        }
        UiAction::ToggleKeyboard => {
            ui.show_keyboard = !ui.show_keyboard;
            ui.render(canvas, fonts, client.model(), messages);
            fb.flush(canvas, 0, 0, fb.width, fb.height, RefreshMode::Quality)?;
        }
        UiAction::FontSmaller => {
            ui.font_size = (ui.font_size - 4.0).max(18.0);
            ui.render(canvas, fonts, client.model(), messages);
            fb.flush(canvas, 0, 0, fb.width, fb.height, RefreshMode::Quality)?;
        }
        UiAction::FontLarger => {
            ui.font_size = (ui.font_size + 4.0).min(42.0);
            ui.render(canvas, fonts, client.model(), messages);
            fb.flush(canvas, 0, 0, fb.width, fb.height, RefreshMode::Quality)?;
        }
        UiAction::Send => {
            let prompt = ui.input_text.trim().to_string();
            if prompt.is_empty() {
                return Ok(false);
            }
            ui.input_text.clear();
            ui.shift = true;
            ui.scroll_offset = 0;
            messages.push(ChatMessage {
                role: Role::User,
                text: prompt,
            });
            ui.status_line = Some("Thinking...".to_string());
            ui.render(canvas, fonts, client.model(), messages);
            fb.flush(canvas, 0, 0, fb.width, fb.height, RefreshMode::Fast)?;

            let api_history: Vec<ChatMessage> = messages
                .iter()
                .filter(|m| m.role != Role::Notice)
                .cloned()
                .collect();

            match client.send_chat(&api_history) {
                Ok(reply) => {
                    ui.status_line = None;
                    messages.push(ChatMessage {
                        role: Role::Model,
                        text: reply,
                    });
                }
                Err(err) => {
                    ui.status_line = None;
                    messages.push(ChatMessage {
                        role: Role::Notice,
                        text: format!("Error: {}", err),
                    });
                }
            }

            ui.render(canvas, fonts, client.model(), messages);
            fb.flush(canvas, 0, 0, fb.width, fb.height, RefreshMode::Quality)?;
        }
    }
    Ok(false)
}

fn render_keyboard_and_input(
    ui: &mut ChatUiState,
    canvas: &mut Canvas,
    fonts: &Fonts,
    _client: &GeminiClient,
    _messages: &[ChatMessage],
    fb: &mut KoboFramebuffer,
) -> Result<()> {
    ui.render_bottom_bar(canvas, fonts);
    let bottom_h = (INPUT_HEIGHT + KEYBOARD_HEIGHT) as usize;
    let y = fb.height.saturating_sub(bottom_h);
    fb.flush(canvas, 0, y, fb.width, bottom_h, RefreshMode::Fast)
}
