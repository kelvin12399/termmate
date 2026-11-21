// 布局记忆：侧栏宽度 + 整个窗口大小。
//
// 窗口大小由 Rust 侧在启动前还原（visible:false → set_size → show），
// 并且在 Resized / CloseRequested 里落盘 —— 前端不再碰窗口 API，
// 浏览器 harness 里也不用假装自己有窗口。
// 侧栏宽度按「占窗口宽度的比例」存，窗口变大变小时分割条跟着等比走，
// 不会出现「窗口拉大了、侧栏还钉在原宽」的错位感。

import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

const SIDE_MIN = 320;
const SIDE_MAX = 420;
const SIDE_DEFAULT = 380;

interface LayoutView {
  window_width: number;
  window_height: number;
  window_maximized: boolean;
  side_ratio: number;
}

let sideRatio = SIDE_DEFAULT / 1100;
let dragging = false;

function clampSide(px: number): number {
  return Math.round(Math.min(SIDE_MAX, Math.max(SIDE_MIN, px)));
}

function setSideWidth(px: number): void {
  document.documentElement.style.setProperty("--side-w", `${clampSide(px)}px`);
}

function sideWidth(): number {
  const raw = getComputedStyle(document.documentElement).getPropertyValue("--side-w");
  const px = Number.parseFloat(raw);
  return Number.isFinite(px) && px > 0 ? px : SIDE_DEFAULT;
}

function applySideFromRatio(): void {
  setSideWidth(sideRatio * window.innerWidth);
}

async function saveSideRatio(): Promise<void> {
  sideRatio = sideWidth() / window.innerWidth;
  try {
    await invoke("set_layout", { sideRatio });
  } catch {
    // harness / 浏览器里没有后端时静默跳过
  }
}

export async function initLayout(): Promise<void> {
  try {
    const lay = await invoke<LayoutView>("get_layout");
    if (Number.isFinite(lay.side_ratio) && lay.side_ratio > 0 && lay.side_ratio < 1) {
      sideRatio = lay.side_ratio;
    }
  } catch {
    // 同上
  }
  applySideFromRatio();

  const resizer = document.getElementById("side-resizer");
  if (resizer) {
    resizer.addEventListener("pointerdown", (e) => {
      if (e.button !== 0) return;
      dragging = true;
      resizer.classList.add("active");
      try {
        resizer.setPointerCapture(e.pointerId);
      } catch {
        /* 合成事件没有活动 pointerId 时退化为普通拖动 */
      }
      e.preventDefault();
    });
    resizer.addEventListener("pointermove", (e) => {
      if (!dragging) return;
      setSideWidth(e.clientX);
    });
    const stop = (e: PointerEvent) => {
      if (!dragging) return;
      dragging = false;
      resizer.classList.remove("active");
      if (resizer.hasPointerCapture(e.pointerId)) {
        resizer.releasePointerCapture(e.pointerId);
      }
      void saveSideRatio();
    };
    resizer.addEventListener("pointerup", stop);
    resizer.addEventListener("pointercancel", stop);
  }

  window.addEventListener("resize", applySideFromRatio);

  // AI 改布局时跟着动 —— 人和 AI 看的是同一块屏
  await listen<LayoutView>("layout://changed", (e) => {
    if (Number.isFinite(e.payload.side_ratio) && e.payload.side_ratio > 0 && e.payload.side_ratio < 1) {
      sideRatio = e.payload.side_ratio;
      applySideFromRatio();
    }
  });
}
