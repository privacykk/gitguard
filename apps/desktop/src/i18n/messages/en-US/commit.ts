import type { MessageSchema } from "../zh-CN";

const commit = {
  sha: "SHA",
  author: "Author",
  time: "Time",
  expand: "Show all {count}",
  collapse: "Collapse",
  empty: "No commits to display.",
} satisfies MessageSchema["commit"];

export default commit;
