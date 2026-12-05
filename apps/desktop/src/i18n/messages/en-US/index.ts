import type { MessageSchema } from "../zh-CN";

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

const enUS = {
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
} satisfies MessageSchema;

export default enUS;
