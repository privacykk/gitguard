import { onMounted, onUnmounted, ref } from "vue";

import type { AppView } from "../navigation";

/** 侧边栏收起状态的本地记忆键；纯视觉偏好，不参与任何安全判断。 */
const SIDEBAR_STORAGE_KEY = "gitguard.sidebarCollapsed";

/** 读取上次的收起状态；存储不可用时按展开处理。 */
function readSidebarCollapsed(): boolean {
  try {
    return window.localStorage.getItem(SIDEBAR_STORAGE_KEY) === "true";
  } catch {
    return false;
  }
}

/**
 * 页面导航、设置页来源与侧边栏折叠。
 *
 * 只影响展示：切换页面不会改变任何放行决定；快捷键与折叠状态都在这里统一处理。
 */
export function useNavigation() {
  /** 当前页面与设置页的来源页；设置页据此实现 Esc 返回。 */
  const view = ref<AppView>("dashboard");
  const previousView = ref<AppView>("dashboard");
  /** 收起后侧边栏只留图标，给内容区让出宽度。 */
  const sidebarCollapsed = ref(readSidebarCollapsed());
  /** 「确认超时时间已保存」提示；只有后端写入成功才置位，失败不谎报成功。 */
  const timeoutSaved = ref(false);

  /** 切换侧边栏展开/收起，并记住选择。 */
  function toggleSidebar(): void {
    sidebarCollapsed.value = !sidebarCollapsed.value;
    try {
      window.localStorage.setItem(
        SIDEBAR_STORAGE_KEY,
        String(sidebarCollapsed.value),
      );
    } catch {
      // 存储不可用只影响下次打开的默认状态，不阻断当前操作。
    }
  }

  /**
   * 切换页面。
   *
   * 只有离开业务页面时才更新来源页，因此从设置页跳到确认页再回来不会丢失原位置。
   */
  function navigate(next: AppView): void {
    if (next === view.value) {
      return;
    }
    if (view.value !== "settings") {
      previousView.value = view.value;
    }
    if (next !== "settings") {
      timeoutSaved.value = false;
    }
    view.value = next;
  }

  function openSettings(): void {
    navigate("settings");
  }

  function closeSettings(): void {
    const target =
      previousView.value === "settings" ? "dashboard" : previousView.value;
    navigate(target);
  }

  /** macOS 的 ⌘, 与其它系统的 Ctrl+, 同时接受，避免平台判断出错时快捷键失效。 */
  function isSettingsShortcut(event: KeyboardEvent): boolean {
    return (
      (event.metaKey || event.ctrlKey) &&
      !event.altKey &&
      (event.key === "," || event.code === "Comma")
    );
  }

  function handleKeydown(event: KeyboardEvent): void {
    if (isSettingsShortcut(event)) {
      event.preventDefault();
      openSettings();
      return;
    }
    if (event.key === "Escape" && view.value === "settings") {
      event.preventDefault();
      closeSettings();
    }
  }

  onMounted(() => window.addEventListener("keydown", handleKeydown));
  onUnmounted(() => window.removeEventListener("keydown", handleKeydown));

  return {
    view,
    sidebarCollapsed,
    timeoutSaved,
    navigate,
    openSettings,
    closeSettings,
    toggleSidebar,
  };
}