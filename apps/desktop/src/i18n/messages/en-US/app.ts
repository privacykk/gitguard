import type { MessageSchema } from "../zh-CN";

const app = {
  title: "GitGuard",
  subtitle: "Local-first Git push protection",
  desktopUnavailable:
    "No desktop backend detected: this page is read-only and pushes are still rejected (fail-closed).",
  productStage: "Push confirmation MVP",
} satisfies MessageSchema["app"];

export default app;
