import { describe, expect, it } from "vitest";
import { createApp } from "vue";
import { elementPlus } from "./elementPlus";
import styleSource from "./style.css?raw";

/** 以原始文本读入所有单文件组件，用来收集模板里出现的 `el-*` 标签。 */
const templates = import.meta.glob(["./**/*.vue"], {
  query: "?raw",
  import: "default",
  eager: true,
}) as Record<string, string>;

function toPascalCase(tag: string): string {
  return tag
    .split("-")
    .map((part) => part.charAt(0).toUpperCase() + part.slice(1))
    .join("");
}

describe("Element Plus 按需注册", () => {
  it("模板里用到的 el-* 组件都已在 elementPlus.ts 中注册", () => {
    const app = createApp({});
    app.use(elementPlus);

    const missing: string[] = [];
    let used = 0;
    for (const source of Object.values(templates)) {
      for (const match of source.matchAll(/<el-([a-z0-9-]+)/g)) {
        used += 1;
        const name = `El${toPascalCase(match[1])}`;
        if (app.component(name) === undefined) {
          missing.push(`${name}（${match[0]}）`);
        }
      }
    }

    // 防止 glob 意外读不到文件时这条断言变成空转。
    expect(used).toBeGreaterThan(0);
    expect(missing).toEqual([]);
  });
});

/**
 * 样式文件例外表：标签 → `style.css` 里实际承载它样式的 theme-chalk 文件。
 *
 * `el-icon` 的基础样式在 `base.css`；`el-menu-item` 与 `el-tooltip` 在 Element Plus 2.x
 * 里是没有正文的空文件，样式分别并入了 `el-menu.css` 与 `el-popper.css`。
 */
const STYLE_FILE_EXCEPTIONS: Record<string, string> = {
  "el-icon": "theme-chalk/base.css",
  "el-menu-item": "theme-chalk/el-menu.css",
  "el-tooltip": "theme-chalk/el-popper.css",
};

describe("Element Plus 按需样式", () => {
  it("模板里用到的每个 el-* 都在 style.css 里成对引入 theme-chalk 样式", () => {
    expect(styleSource).toContain("theme-chalk/el-button.css");

    const tags = new Set<string>();
    for (const template of Object.values(templates)) {
      for (const match of template.matchAll(/<el-([a-z0-9-]+)/g)) {
        tags.add(`el-${match[1]}`);
      }
    }
    expect(tags.size).toBeGreaterThan(0);

    const missing = [...tags].filter((tag) => {
      const file = STYLE_FILE_EXCEPTIONS[tag] ?? `theme-chalk/${tag}.css`;
      return !styleSource.includes(file);
    });

    expect(missing).toEqual([]);
  });

  it("样式例外表本身指向真实存在的 theme-chalk 文件", () => {
    for (const [tag, file] of Object.entries(STYLE_FILE_EXCEPTIONS)) {
      expect(
        styleSource,
        `${tag} 的样式例外指向 ${file}，但它没有被引入`,
      ).toContain(file);
    }
  });
});
