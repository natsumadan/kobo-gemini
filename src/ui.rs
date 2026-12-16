use crate::display::{Canvas, Fonts};
use crate::gemini::{ChatMessage, Role};

pub const HEADER_HEIGHT: i32 = 96;
pub const INPUT_HEIGHT: i32 = 96;
pub const KEYBOARD_HEIGHT: i32 = 480;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UiAction {
    None,
    KeyChar(char),
    Backspace,
    Space,
    ToggleShift,
    ToggleSymbols,
    ToggleKeyboard,
    FontSmaller,
    FontLarger,
    Send,
    ClearChat,
    FullRefresh,
    ScrollUp,
    ScrollDown,
    Exit,
}

#[derive(Debug, Clone)]
pub struct HitRect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub action: UiAction,
}

impl HitRect {
    pub fn contains(&self, px: i32, py: i32) -> bool {
        px >= self.x && px < self.x + self.w && py >= self.y && py < self.y + self.h
    }
}

pub struct ChatUiState {
    pub input_text: String,
    pub shift: bool,
    pub symbols: bool,
    pub show_keyboard: bool,
    pub font_size: f32,
    pub scroll_offset: i32, // pixels scrolled up from the bottom
    pub status_line: Option<String>,
    pub hit_rects: Vec<HitRect>,
}

impl Default for ChatUiState {
    fn default() -> Self {
        Self {
            input_text: String::new(),
            shift: true,
            symbols: false,
            show_keyboard: true,
            font_size: 28.0,
            scroll_offset: 0,
            status_line: None,
            hit_rects: Vec::new(),
        }
    }
}

impl ChatUiState {
    pub fn handle_tap(&mut self, x: i32, y: i32) -> UiAction {
        for rect in &self.hit_rects {
            if rect.contains(x, y) {
                return rect.action.clone();
            }
        }
        // Snap to nearest hit target within 18px so small gaps between keys don't drop taps
        let mut best: Option<(i32, &HitRect)> = None;
        for rect in &self.hit_rects {
            let dx = if x < rect.x {
                rect.x - x
            } else if x >= rect.x + rect.w {
                x - (rect.x + rect.w - 1)
            } else {
                0
            };
            let dy = if y < rect.y {
                rect.y - y
            } else if y >= rect.y + rect.h {
                y - (rect.y + rect.h - 1)
            } else {
                0
            };
            let dist_sq = dx * dx + dy * dy;
            if dist_sq <= 18 * 18 {
                if best.map_or(true, |(b, _)| dist_sq < b) {
                    best = Some((dist_sq, rect));
                }
            }
        }
        best.map(|(_, r)| r.action.clone()).unwrap_or(UiAction::None)
    }

    pub fn render(
        &mut self,
        canvas: &mut Canvas,
        fonts: &Fonts,
        model_name: &str,
        messages: &[ChatMessage],
    ) {
        self.hit_rects.clear();
        let w = canvas.width as i32;
        let h = canvas.height as i32;

        canvas.clear(255);

        let kb_h = if self.show_keyboard { KEYBOARD_HEIGHT } else { 0 };
        let keyboard_y = h - kb_h;
        let input_y = keyboard_y - INPUT_HEIGHT;
        let chat_y = HEADER_HEIGHT;
        let chat_h = input_y - chat_y;

        self.render_header(canvas, fonts, w, model_name);
        self.render_messages(canvas, fonts, w, chat_y, chat_h, messages);
        self.render_input_bar(canvas, fonts, w, input_y);
        if self.show_keyboard {
            self.render_keyboard(canvas, fonts, w, keyboard_y);
        }
    }

    /// Fast re-render of only the input bar and keyboard (used while typing).
    pub fn render_bottom_bar(&mut self, canvas: &mut Canvas, fonts: &Fonts) {
        let w = canvas.width as i32;
        let h = canvas.height as i32;
        let kb_h = if self.show_keyboard { KEYBOARD_HEIGHT } else { 0 };
        let keyboard_y = h - kb_h;
        let input_y = keyboard_y - INPUT_HEIGHT;

        // Keep header hit_rects, replace input/keyboard hit_rects
        self.hit_rects.retain(|r| r.y < HEADER_HEIGHT);
        self.render_input_bar(canvas, fonts, w, input_y);
        if self.show_keyboard {
            self.render_keyboard(canvas, fonts, w, keyboard_y);
        }
    }

    fn render_header(&mut self, canvas: &mut Canvas, fonts: &Fonts, w: i32, model_name: &str) {
        canvas.fill_rect(0, 0, w, HEADER_HEIGHT, 245);
        canvas.fill_rect(0, HEADER_HEIGHT - 3, w, 3, 0);

        canvas.draw_text(&fonts.bold, 34.0, 24, 50, "Kobo Gemini", 0);
        canvas.draw_text(&fonts.regular, 20.0, 24, 78, model_name, 90);

        let kb_label = if self.show_keyboard { "HideKB" } else { "ShowKB" };
        let buttons = [
            ("A-", UiAction::FontSmaller),
            ("A+", UiAction::FontLarger),
            (kb_label, UiAction::ToggleKeyboard),
            ("Up", UiAction::ScrollUp),
            ("Dn", UiAction::ScrollDown),
            ("Clear", UiAction::ClearChat),
            ("Ref", UiAction::FullRefresh),
            ("Exit", UiAction::Exit),
        ];

        let mut right_x = w - 16;
        let btn_h = 60;
        let btn_y = (HEADER_HEIGHT - btn_h) / 2;

        for (label, action) in buttons.into_iter().rev() {
            let text_w = canvas.measure_text(&fonts.bold, 22.0, label);
            let btn_w = (text_w + 26).max(68);
            right_x -= btn_w;
            canvas.draw_rounded_box(right_x, btn_y, btn_w, btn_h, 10, 255, Some((2, 0)));
            let tx = right_x + (btn_w - text_w) / 2;
            canvas.draw_text(&fonts.bold, 22.0, tx, btn_y + 39, label, 0);
            self.hit_rects.push(HitRect {
                x: right_x,
                y: btn_y,
                w: btn_w,
                h: btn_h,
                action,
            });
            right_x -= 10;
        }
    }

    fn render_messages(
        &mut self,
        canvas: &mut Canvas,
        fonts: &Fonts,
        w: i32,
        chat_y: i32,
        chat_h: i32,
        messages: &[ChatMessage],
    ) {
        let font_size = self.font_size;
        let line_height = (font_size * 1.35).round() as i32;
        let bubble_pad_x = 22;
        let bubble_pad_y = 16;
        let max_bubble_w = (w as f32 * 0.84) as i32;
        let text_max_w = max_bubble_w - bubble_pad_x * 2;
        let margin_x = 24;
        let gap = 18;

        struct LayoutMsg {
            is_user: bool,
            lines: Vec<String>,
            box_w: i32,
            box_h: i32,
        }

        let mut layout = Vec::with_capacity(messages.len());
        let mut total_h = gap;

        for msg in messages {
            let display_text = if msg.role == Role::Model {
                clean_markdown_for_eink(&msg.text)
            } else {
                msg.text.clone()
            };
            let lines = canvas.wrap_text(&fonts.regular, font_size, &display_text, text_max_w);
            let mut widest = 0;
            for l in &lines {
                widest = widest.max(canvas.measure_text(&fonts.regular, font_size, l));
            }
            let label = match msg.role {
                Role::User => "You",
                Role::Model => "Gemini",
                Role::Notice => "Notice",
            };
            widest = widest.max(canvas.measure_text(&fonts.bold, 20.0, label));

            let box_w = (widest + bubble_pad_x * 2).min(max_bubble_w).max(160);
            let box_h = 28 + (lines.len() as i32 * line_height) + bubble_pad_y * 2;
            total_h += box_h + gap;
            layout.push(LayoutMsg {
                is_user: msg.role == Role::User,
                lines,
                box_w,
                box_h,
            });
        }

        if let Some(status) = &self.status_line {
            let lines = canvas.wrap_text(&fonts.regular, 24.0, status, text_max_w);
            let box_h = 24 + (lines.len() as i32 * 32) + bubble_pad_y * 2;
            total_h += box_h + gap;
            layout.push(LayoutMsg {
                is_user: false,
                lines,
                box_w: max_bubble_w,
                box_h,
            });
        }

        let max_scroll = (total_h - chat_h).max(0);
        self.scroll_offset = self.scroll_offset.clamp(0, max_scroll);

        let mut cur_y = if total_h <= chat_h {
            chat_y + gap
        } else {
            chat_y + chat_h - total_h + self.scroll_offset + gap
        };

        let clip_top = chat_y;
        let clip_bottom = chat_y + chat_h;

        for item in layout {
            let box_y = cur_y;
            cur_y += item.box_h + gap;

            if box_y + item.box_h <= clip_top || box_y >= clip_bottom {
                continue;
            }

            let box_x = if item.is_user {
                w - margin_x - 14 - item.box_w
            } else {
                margin_x
            };
            let fill = if item.is_user { 235 } else { 255 };
            let border = if item.is_user { (2, 100) } else { (2, 0) };

            canvas.draw_rounded_box_clipped(
                box_x,
                box_y,
                item.box_w,
                item.box_h,
                14,
                fill,
                Some(border),
                clip_top,
                clip_bottom,
            );

            let role_label = if item.is_user { "You" } else { "Gemini" };
            let label_y = box_y + bubble_pad_y + 16;
            if label_y >= clip_top + 18 && label_y <= clip_bottom - 8 {
                canvas.draw_text(
                    &fonts.bold,
                    20.0,
                    box_x + bubble_pad_x,
                    label_y,
                    role_label,
                    70,
                );
            }

            let mut text_y = box_y + bubble_pad_y + 20 + line_height;
            for line in &item.lines {
                if text_y >= clip_top + (font_size as i32) && text_y <= clip_bottom - 8 {
                    canvas.draw_text(&fonts.regular, font_size, box_x + bubble_pad_x, text_y, line, 0);
                }
                text_y += line_height;
            }
        }

        // Draw scrollbar indicator if content overflows chat_h
        if max_scroll > 0 {
            let track_x = w - 12;
            let track_y = chat_y + 8;
            let track_h = chat_h - 16;
            canvas.fill_rect(track_x, track_y, 6, track_h, 225);

            let thumb_h = ((chat_h as f32 / total_h as f32) * track_h as f32)
                .round()
                .max(40.0) as i32;
            let scroll_frac = 1.0 - (self.scroll_offset as f32 / max_scroll as f32);
            let thumb_y = track_y + ((track_h - thumb_h) as f32 * scroll_frac).round() as i32;
            canvas.fill_rect(track_x, thumb_y, 6, thumb_h, 60);
        }

        canvas.fill_rect(0, HEADER_HEIGHT - 3, w, 3, 0);
    }

    fn render_input_bar(&mut self, canvas: &mut Canvas, fonts: &Fonts, w: i32, input_y: i32) {
        canvas.fill_rect(0, input_y, w, INPUT_HEIGHT, 248);
        canvas.fill_rect(0, input_y, w, 3, 0);

        let send_w = 160;
        let box_x = 18;
        let box_y = input_y + 14;
        let box_h = INPUT_HEIGHT - 28;
        let box_w = w - send_w - 50;

        canvas.draw_rounded_box(box_x, box_y, box_w, box_h, 12, 255, Some((2, 0)));

        let display_text = if self.input_text.is_empty() {
            if self.show_keyboard {
                "Tap keys below to ask Gemini...".to_string()
            } else {
                "Tap here or ShowKB to type...".to_string()
            }
        } else {
            format!("{}|", self.input_text)
        };
        let text_color = if self.input_text.is_empty() { 140 } else { 0 };

        let mut shown = display_text;
        while canvas.measure_text(&fonts.regular, 28.0, &shown) > box_w - 32 && shown.len() > 4 {
            let mut chars = shown.chars();
            chars.next();
            shown = chars.as_str().to_string();
        }
        canvas.draw_text(&fonts.regular, 28.0, box_x + 16, box_y + 44, &shown, text_color);

        // Tapping the input box when keyboard is hidden opens the keyboard
        if !self.show_keyboard {
            self.hit_rects.push(HitRect {
                x: box_x,
                y: box_y,
                w: box_w,
                h: box_h,
                action: UiAction::ToggleKeyboard,
            });
        }

        let send_x = box_x + box_w + 14;
        canvas.draw_rounded_box(send_x, box_y, send_w, box_h, 12, 20, Some((2, 0)));
        let sw = canvas.measure_text(&fonts.bold, 28.0, "Send");
        canvas.draw_text(
            &fonts.bold,
            28.0,
            send_x + (send_w - sw) / 2,
            box_y + 44,
            "Send",
            255,
        );
        self.hit_rects.push(HitRect {
            x: send_x,
            y: box_y,
            w: send_w,
            h: box_h,
            action: UiAction::Send,
        });
    }

    fn render_keyboard(&mut self, canvas: &mut Canvas, fonts: &Fonts, w: i32, kb_y: i32) {
        canvas.fill_rect(0, kb_y, w, KEYBOARD_HEIGHT, 232);
        canvas.fill_rect(0, kb_y, w, 2, 0);

        let rows: Vec<Vec<(String, f32, UiAction)>> = if !self.symbols {
            let r1 = ["q", "w", "e", "r", "t", "y", "u", "i", "o", "p"];
            let r2 = ["a", "s", "d", "f", "g", "h", "j", "k", "l"];
            let r3 = ["z", "x", "c", "v", "b", "n", "m"];

            let mut row1 = Vec::new();
            for k in r1 {
                let ch = if self.shift { k.to_ascii_uppercase() } else { k.to_string() };
                let c = ch.chars().next().unwrap();
                row1.push((ch, 1.0, UiAction::KeyChar(c)));
            }
            let mut row2 = Vec::new();
            for k in r2 {
                let ch = if self.shift { k.to_ascii_uppercase() } else { k.to_string() };
                let c = ch.chars().next().unwrap();
                row2.push((ch, 1.0, UiAction::KeyChar(c)));
            }
            let mut row3 = vec![(
                if self.shift { "SHIFT" } else { "shift" }.to_string(),
                1.5,
                UiAction::ToggleShift,
            )];
            for k in r3 {
                let ch = if self.shift { k.to_ascii_uppercase() } else { k.to_string() };
                let c = ch.chars().next().unwrap();
                row3.push((ch, 1.0, UiAction::KeyChar(c)));
            }
            row3.push(("DEL".to_string(), 1.5, UiAction::Backspace));

            let row4 = vec![
                ("123".to_string(), 1.5, UiAction::ToggleSymbols),
                (",".to_string(), 1.0, UiAction::KeyChar(',')),
                ("Space".to_string(), 4.5, UiAction::Space),
                (".".to_string(), 1.0, UiAction::KeyChar('.')),
                ("?".to_string(), 1.0, UiAction::KeyChar('?')),
                ("Send".to_string(), 1.8, UiAction::Send),
            ];
            vec![row1, row2, row3, row4]
        } else {
            let row1: Vec<_> = ['1', '2', '3', '4', '5', '6', '7', '8', '9', '0']
                .into_iter()
                .map(|c| (c.to_string(), 1.0, UiAction::KeyChar(c)))
                .collect();
            let row2: Vec<_> = ['@', '#', '$', '%', '&', '*', '-', '+', '(', ')']
                .into_iter()
                .map(|c| (c.to_string(), 1.0, UiAction::KeyChar(c)))
                .collect();
            let mut row3: Vec<(String, f32, UiAction)> =
                vec![("ABC".to_string(), 1.5, UiAction::ToggleSymbols)];
            for c in ['!', '"', '\'', ':', ';', '/', '_'] {
                row3.push((c.to_string(), 1.0, UiAction::KeyChar(c)));
            }
            row3.push(("DEL".to_string(), 1.5, UiAction::Backspace));

            let row4 = vec![
                ("ABC".to_string(), 1.5, UiAction::ToggleSymbols),
                (",".to_string(), 1.0, UiAction::KeyChar(',')),
                ("Space".to_string(), 4.5, UiAction::Space),
                (".".to_string(), 1.0, UiAction::KeyChar('.')),
                ("?".to_string(), 1.0, UiAction::KeyChar('?')),
                ("Send".to_string(), 1.8, UiAction::Send),
            ];
            vec![row1, row2, row3, row4]
        };

        let pad_x = 16;
        let pad_y = 12;
        let gap = 10;
        let row_h = (KEYBOARD_HEIGHT - pad_y * 2 - gap * 3) / 4;

        for (r_idx, row) in rows.into_iter().enumerate() {
            let total_weight: f32 = row.iter().map(|(_, wt, _)| *wt).sum();
            let avail_w = w - pad_x * 2 - gap * (row.len() as i32 - 1);
            let mut cur_x = pad_x;
            let ry = kb_y + pad_y + r_idx as i32 * (row_h + gap);

            for (label, weight, action) in row {
                let kw = ((avail_w as f32) * (weight / total_weight)).round() as i32;
                let is_primary = matches!(action, UiAction::Send);
                let fill = if is_primary { 30 } else { 255 };
                let text_col = if is_primary { 255 } else { 0 };

                canvas.draw_rounded_box(cur_x, ry, kw, row_h, 10, fill, Some((2, 40)));
                let tw = canvas.measure_text(&fonts.bold, 28.0, &label);
                canvas.draw_text(
                    &fonts.bold,
                    28.0,
                    cur_x + (kw - tw) / 2,
                    ry + (row_h + 20) / 2,
                    &label,
                    text_col,
                );

                self.hit_rects.push(HitRect {
                    x: cur_x,
                    y: ry,
                    w: kw,
                    h: row_h,
                    action,
                });

                cur_x += kw + gap;
            }
        }
    }
}

fn clean_markdown_for_eink(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for line in text.lines() {
        let trimmed = line.trim_start();
        let cleaned_line = if let Some(rest) = trimmed.strip_prefix("- ").or_else(|| trimmed.strip_prefix("* ")) {
            format!("• {}", rest)
        } else if trimmed.starts_with('#') {
            trimmed.trim_start_matches('#').trim_start().to_string()
        } else {
            line.to_string()
        };
        let cleaned_line = cleaned_line.replace("**", "").replace("__", "").replace('`', "");
        if !out.is_empty() {
            out.push('\n');
        }
        out.push_str(&cleaned_line);
    }
    out
}
