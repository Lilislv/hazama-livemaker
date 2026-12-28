//! Manual panning uses the same component positions as the game's OnIdle scripts.
//! Offsets are game pixels, independent of the HD renderer and host window size.
use super::{Read, Seek, Value, Vm};
use crate::scene::{HEIGHT, OFFSET_X, OFFSET_Y, TOP, VISIBLE, WIDTH};

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum PanSurface {
    History,
    Navigator,
    Document,
    Thumbnails,
    List(&'static str),
    Text(&'static str),
}

impl PanSurface {
    pub fn edge_handler(self, sender: &str) -> bool {
        match self {
            Self::Navigator => sender == "矩形",
            Self::Document => matches!(sender, "矩形スクロール" | "書簡背景" | "書簡背景2"),
            Self::List(name) | Self::Text(name) => sender == name,
            Self::History | Self::Thumbnails => false,
        }
    }
}

impl<R: Read + Seek> Vm<R> {
    fn pan_number(&self, name: &str, key: usize) -> i32 {
        self.scene.get(name, key, None).number().unwrap_or_default()
    }

    pub fn pan_surface(&self) -> Option<PanSurface> {
        let s = &self.scene;
        if s.contains("履歴用メッセージボックス") && s.contains("履歴用スクロールバー")
        {
            return (!self.user_events_blocked()).then_some(PanSurface::History);
        }
        let var = |name: &str| {
            self.variables
                .get(name)
                .and_then(|v| v.number().ok())
                .unwrap_or_default()
        };
        if self.user_events_blocked()
            || [
                "システムメニュー背景",
                "ロードシールド",
                "シールド",
                "黒フェード",
                "黒塗り",
            ]
            .iter()
            .any(|name| s.contains(name))
        {
            return None;
        }
        let visible = |name: &str| s.contains(name) && self.pan_number(name, VISIBLE) != 0;
        if visible("リファレンス詳細") {
            if var("回転中") != 0 || !visible("戻る") || s.contains("戻るs") {
                return None;
            }
            return Some(PanSurface::Document);
        }
        if s.contains("ワード背景") {
            if !visible("戻る") || s.contains("新移動") || s.contains("テキスト移動") {
                return None;
            }
            if visible("テキストサブ矩形") {
                return [
                    "人物解説テキスト",
                    "場所詳細",
                    "出来事テキスト",
                    "物テキスト",
                ]
                .into_iter()
                .find(|name| {
                    s.idle_handler(name)
                        .is_some_and(|h| h.ends_with(":00001882"))
                })
                .map(PanSurface::Text);
            }
            return ["事件矩形", "物矩形", "ギャラリー矩形"]
                .into_iter()
                .find(|name| {
                    s.idle_handler(name)
                        .is_some_and(|h| h.ends_with(":000019B6"))
                })
                .map(PanSurface::List);
        }
        if visible("サムネイル土台") && visible("戻る") && !s.contains("次ページ") {
            return Some(PanSurface::Thumbnails);
        }
        // The navigator remains allocated behind several modal screens.
        if s.contains("タイム基準位置")
            && s.idle_handler("矩形")
                .is_some_and(|h| h.ends_with(":0000026B"))
            && var("スクロール禁止") == 0
            && var("ナビ→リファレンス") == 0
            && var("特別制御") == 0
            && !matches!(var("全体進行"), 110 | 140)
            && !s.contains("開始")
        {
            return Some(PanSurface::Navigator);
        }
        None
    }

    /// Positive deltas move the viewport right and down. A drag cannot carry
    /// over to a different screen, even if a script changes it mid-gesture.
    pub fn pan_by(&mut self, surface: PanSurface, dx: i32, dy: i32) -> Result<(), String> {
        if self.pan_surface() != Some(surface) {
            return Ok(());
        }
        let (w, h) = self.scene.size();
        let (w, h) = (w as i32, h as i32);
        let num = |n, k| self.pan_number(n, k);
        let next = |pos: i32, delta: i32, lo: i32, hi: i32| {
            if delta == 0 {
                pos
            } else {
                pos.saturating_add(delta).clamp(lo, hi.max(lo))
            }
        };
        match surface {
            PanSurface::History if dy != 0 => {
                let bar = "履歴用スクロールバー";
                let name = "履歴用メッセージボックス";
                let current = num(bar, crate::scene::SLIDER_VALUE);
                let y = next(current.max(0), dy, 0, num(bar, crate::scene::SLIDER_MAX));
                let height = num(name, HEIGHT);
                let format = self
                    .variables
                    .get("メッセージボックス名")
                    .and_then(|v| v.as_text().ok())
                    .unwrap_or("メッセージボックス");
                self.scene
                    .set(bar, crate::scene::SLIDER_VALUE, Value::Integer(y))?;
                self.scene.call_history(name, y, height, format)?;
            }
            PanSurface::Navigator => {
                let min_x = self
                    .variables
                    .get("スクロール制限値x")
                    .and_then(|v| v.number().ok())
                    .unwrap_or_default();
                let x = next(num("矩形", OFFSET_X), dx, min_x, num("矩形", WIDTH) - w);
                let y = next(num("矩形", OFFSET_Y), dy, 0, num("矩形", HEIGHT) - h);
                if dx != 0 {
                    self.scene.set("矩形", OFFSET_X, Value::Integer(x))?;
                    self.variables
                        .insert("矩形x座標保存".into(), Value::Integer(x));
                }
                if dy != 0 {
                    for layer in ["矩形", "タイム基準位置"] {
                        self.scene.set(layer, OFFSET_Y, Value::Integer(y))?;
                    }
                    self.variables
                        .insert("矩形y座標保存".into(), Value::Integer(y));
                }
            }
            PanSurface::Document => {
                let n = "リファレンス詳細";
                let letter = self.scene.contains("書簡背景") || self.scene.contains("書簡背景2");
                let width = num(n, WIDTH);
                let height = num(n, HEIGHT);
                // The normal sheet starts below the title. Reports have a
                // larger footer, and letters pan past their margins.
                let extra = if self.scene.contains("レポート背景") {
                    150
                } else {
                    num(n, TOP).max(0)
                };
                let max_y = height - h + extra;
                let (min_x, max_x) = if letter {
                    (400, width.max(400))
                } else if width > 800 && !self.scene.contains("土台") {
                    (0, width - w + 300)
                } else {
                    (0, 0)
                };
                let (dx, dy) = if max_y <= 0 && dx == 0 {
                    (dy, 0)
                } else {
                    (dx, dy)
                };
                let x = next(num(n, OFFSET_X), dx, min_x, max_x);
                let y = next(num(n, OFFSET_Y), dy, 0, max_y);
                if dx != 0 && max_x > min_x {
                    self.scene.set(n, OFFSET_X, Value::Integer(x))?;
                }
                if dy != 0 && max_y > 0 {
                    for layer in [n, "部分詳細裏2", "部分詳細2"] {
                        if self.scene.contains(layer) {
                            self.scene.set(layer, OFFSET_Y, Value::Integer(y))?;
                        }
                    }
                }
            }
            PanSurface::List(name) if dy != 0 => {
                let y = next(num(name, OFFSET_Y), dy, 0, num(name, HEIGHT) - h);
                self.scene.set(name, OFFSET_Y, Value::Integer(y))?;
            }
            PanSurface::Text(name) if dy != 0 => {
                let end = num(name, HEIGHT) - num("テキストサブ矩形", HEIGHT);
                if end <= 0 {
                    return Ok(());
                }
                let y = next(num(name, TOP), dy.saturating_neg(), -end, 5);
                self.scene.set(name, TOP, Value::Integer(y))?;
            }
            _ => {}
        }
        Ok(())
    }
}
