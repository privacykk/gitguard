import app from "./app";
import nav from "./nav";
import common from "./common";
import {
  hookStatus,
  identityStatus,
  bindingMode,
  repoIdentityStatus,
  identityConfigStatus,
  gitConfigScope,
} from "./status";
import dashboard from "./dashboard";
import identities from "./identities";
import repositories from "./repositories";
import policies from "./policies";
import approval from "./approval";
import audit from "./audit";
import settings from "./settings";
import language from "./language";
import push from "./push";
import commit from "./commit";
import errors from "./errors";

const zhCN = {
  app,
  nav,
  common,
  hookStatus,
  identityStatus,
  bindingMode,
  repoIdentityStatus,
  identityConfigStatus,
  gitConfigScope,
  dashboard,
  identities,
  repositories,
  policies,
  approval,
  audit,
  settings,
  language,
  push,
  commit,
  errors,
};

/** 消息结构以 zh-CN 为准；各语言包用 `satisfies MessageSchema` 保证 key 与层级一致。 */
export type MessageSchema = typeof zhCN;

export default zhCN;
