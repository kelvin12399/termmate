//! 窗口与侧栏布局的持久化。
//!
//! 存在 `~/.daiqiao/layout.json`：
//! - 普通状态下的窗口宽高（最大化状态单独记一个布尔值，不把全屏尺寸当普通尺寸存）
//! - 侧栏宽度占窗口宽度的比例，窗口变大变小时分割条跟着等比走
//!
//! 这里只负责存取和夹范围；窗口尺寸的还原 / 落盘都在 lib.rs 的 setup 里做。

use serde::{Deserialize, Serialize};
use tauri::{LogicalSize, WebviewWindow};

pub const MIN_WINDOW_WIDTH: u32 = 720;
pub const MAX_WINDOW_WIDTH: u32 = 7680;
pub const MIN_WINDOW_HEIGHT: u32 = 420;
pub const MAX_WINDOW_HEIGHT: u32 = 4320;
pub const MIN_SIDE_RATIO: f64 = 0.02;
pub const MAX_SIDE_RATIO: f64 = 0.8;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Layout {
    pub window_width: u32,
    pub window_height: u32,
    pub window_maximized: bool,
    pub side_ratio: f64,
}

fn default_window_width() -> u32 {
    1100
}

fn default_window_height() -> u32 {
    720
}

fn default_side_ratio() -> f64 {
    380.0 / 1100.0
}

impl Default for Layout {
    fn default() -> Self {
        Self {
            window_width: default_window_width(),
            window_height: default_window_height(),
            window_maximized: false,
            side_ratio: default_side_ratio(),
        }
    }
}

impl Layout {
    /// 把越界的值夹回合理范围。
    ///
    /// 这不是防御性编程的洁癖：配置文件是人和 AI 都能写的，
    /// 窗口宽高写成 100 会小于 Tauri 的最小尺寸，比例写成 2 会让侧栏吃掉整个窗口。
    pub fn clamped(mut self) -> Self {
        self.window_width = self.window_width.clamp(MIN_WINDOW_WIDTH, MAX_WINDOW_WIDTH);
        self.window_height = self.window_height.clamp(MIN_WINDOW_HEIGHT, MAX_WINDOW_HEIGHT);
        self.side_ratio = if self.side_ratio.is_finite() {
            self.side_ratio.clamp(MIN_SIDE_RATIO, MAX_SIDE_RATIO)
        } else {
            default_side_ratio()
        };
        self
    }
}

fn path() -> std::path::PathBuf {
    crate::keys::daiqiao_dir().join("layout.json")
}

pub fn load() -> Layout {
    std::fs::read_to_string(path())
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .map(|l: Layout| l.clamped())
        .unwrap_or_default()
}

pub fn save(layout: &Layout) -> Result<(), String> {
    let dir = crate::keys::daiqiao_dir();
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let text =
        serde_json::to_string_pretty(&layout.clone().clamped()).map_err(|e| e.to_string())?;
    std::fs::write(path(), text).map_err(|e| e.to_string())
}

/// 把窗口当前状态写进 layout.json。
///
/// 最大化时**不**拿全屏尺寸覆盖普通尺寸 —— 那份“正常大小”留在文件里，
/// 下次启动先还原它、再补最大化，用户看到的才是自己调过的那个窗口。
pub fn save_window_state(win: &WebviewWindow) {
    let mut l = load();
    let maximized = win.is_maximized().unwrap_or(false);
    l.window_maximized = maximized;
    if !maximized {
        if let Ok(size) = win.inner_size() {
            let scale = win.scale_factor().unwrap_or(1.0);
            l.window_width = (size.width as f64 / scale).round() as u32;
            l.window_height = (size.height as f64 / scale).round() as u32;
        }
    }
    let _ = save(&l);
}

/// 启动时把上次的窗口尺寸还原回来。
///
/// 窗口在 tauri.conf.json 里是 `visible: false`，就是为了在这里先 setSize、
/// 再 show —— 用户看到的第一个画面就是自己调过的尺寸，不会闪一下默认 1100×720。
pub fn restore(win: &WebviewWindow) {
    let l = load();
    let mut w = l.window_width as f64;
    let mut h = l.window_height as f64;
    // 别把外接大屏上存的尺寸原样塞进小屏：夹回当前屏幕的可用范围
    if let Ok(Some(m)) = win.current_monitor() {
        let scale = m.scale_factor();
        let wa = m.work_area();
        let max_w = wa.size.width as f64 / scale;
        let max_h = wa.size.height as f64 / scale;
        w = w.min(max_w);
        h = h.min(max_h);
    }
    let _ = win.set_size(LogicalSize::new(
        w.round().max(MIN_WINDOW_WIDTH as f64) as u32,
        h.round().max(MIN_WINDOW_HEIGHT as f64) as u32,
    ));
    if l.window_maximized {
        let _ = win.maximize();
    }
}

/// 改布局。只传要改的字段，其余保持不动。
///
/// 给前端拖分割条用（只改 side_ratio），也给 AI 的 layout_set 用
/// （可以连窗口尺寸一起改）。返回改完之后的完整布局。
pub fn set(
    win: Option<&WebviewWindow>,
    window_width: Option<u32>,
    window_height: Option<u32>,
    window_maximized: Option<bool>,
    side_ratio: Option<f64>,
) -> Result<Layout, String> {
    let mut l = load();
    if let Some(w) = window_width {
        l.window_width = w;
    }
    if let Some(h) = window_height {
        l.window_height = h;
    }
    if let Some(m) = window_maximized {
        l.window_maximized = m;
    }
    if let Some(r) = side_ratio {
        l.side_ratio = r;
    }
    let l = l.clamped();
    save(&l)?;

    if let Some(win) = win {
        // 先退出最大化再改尺寸，否则 macOS 会把 set_size 当没看见
        if window_maximized == Some(false) {
            let _ = win.unmaximize();
        }
        if window_width.is_some() || window_height.is_some() {
            let _ = win.set_size(LogicalSize::new(l.window_width, l.window_height));
        }
        if window_maximized == Some(true) {
            let _ = win.maximize();
        }
    }
    Ok(l)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn isolate_home() {
        // 和 appearance/hosts 的测试同一个坑：HOME 不隔离的话会读到真实 ~/.daiqiao
        let dir = std::env::temp_dir().join(format!("dq-layout-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        unsafe { std::env::set_var("HOME", &dir) };
    }

    #[test]
    fn 默认值合理() {
        let l = Layout::default();
        assert_eq!(l.window_width, 1100);
        assert_eq!(l.window_height, 720);
        assert!(!l.window_maximized);
        assert!((l.side_ratio - 380.0 / 1100.0).abs() < 1e-9);
    }

    #[test]
    fn 越界值会被夹回区间() {
        let l = Layout {
            window_width: 100,
            window_height: 50,
            window_maximized: true,
            side_ratio: 5.0,
        }
        .clamped();
        assert_eq!(l.window_width, MIN_WINDOW_WIDTH);
        assert_eq!(l.window_height, MIN_WINDOW_HEIGHT);
        assert_eq!(l.side_ratio, MAX_SIDE_RATIO);
    }

    #[test]
    fn nan比例回到默认() {
        let l = Layout {
            side_ratio: f64::NAN,
            ..Layout::default()
        }
        .clamped();
        assert!((l.side_ratio - default_side_ratio()).abs() < 1e-9);
    }

    #[test]
    fn 存取往返一致() {
        isolate_home();
        let l = Layout {
            window_width: 1280,
            window_height: 800,
            window_maximized: true,
            side_ratio: 0.32,
        };
        save(&l).unwrap();
        let back = load();
        assert_eq!(back, l);
    }

    #[test]
    fn 坏文件回默认值() {
        isolate_home();
        std::fs::create_dir_all(crate::keys::daiqiao_dir()).unwrap();
        std::fs::write(path(), "{ not json").unwrap();
        assert_eq!(load(), Layout::default());
    }
}
