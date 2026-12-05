import { describe, expect, it } from "vitest";
import {
  parseAuditLog,
  parseIdentityConfig,
  parsePushConfirmation,
} from "./api";

/** 一份形状合法的待确认请求，用于验证「合法形状通过、缺字段拒绝」。 */
function validRequest() {
  return {
    requestId: "request-1",
    repositoryPath: "/tmp/example",
    remoteName: "origin",
    remoteUrl: "git@example.com:team/example.git",
    refs: [
      {
        localRef: "refs/heads/main",
        remoteRef: "refs/heads/main",
        kind: "create",
        commits: [
          {
            sha: "0123456789abcdef0123456789abcdef01234567",
            shortSha: "0123456",
            author: "Ada",
            timestamp: "2026-10-24 10:00:00 +0800",
            subject: "Add push confirmation",
          },
        ],
      },
    ],
    timeoutSeconds: 180,
    receivedAtEpochSecs: 1_790_000_000,
  };
}

describe("parsePushConfirmation", () => {
  it("accepts a complete payload", () => {
    const parsed = parsePushConfirmation(validRequest());

    expect(parsed?.requestId).toBe("request-1");
    expect(parsed?.refs[0]?.kind).toBe("create");
    expect(parsed?.refs[0]?.commits[0]?.shortSha).toBe("0123456");
  });

  it("keeps the redacted remote URL produced by the backend", () => {
    // Rust 侧的 `build_view` 已把 userinfo 换成 `***`；前端只做形状校验，
    // 不能再把凭据「补回来」，也不应改写后端给的脱敏结果。
    const request = validRequest();
    request.remoteUrl = "https://***@example.com/team/example.git";

    expect(parsePushConfirmation(request)?.remoteUrl).toBe(
      "https://***@example.com/team/example.git",
    );
  });

  it("keeps the rewrite kind that flags force updates", () => {
    const request = validRequest();
    request.refs[0].kind = "rewrite";

    expect(parsePushConfirmation(request)?.refs[0]?.kind).toBe("rewrite");
  });

  it("rejects payloads that would let the UI confirm an unknown push", () => {
    const withoutRequestId = validRequest();
    delete (withoutRequestId as Record<string, unknown>).requestId;
    expect(parsePushConfirmation(withoutRequestId)).toBeNull();

    const unknownKind = validRequest();
    unknownKind.refs[0].kind = "mirror";
    expect(parsePushConfirmation(unknownKind)).toBeNull();

    const missingCommitField = validRequest();
    delete (missingCommitField.refs[0].commits[0] as Record<string, unknown>)
      .author;
    expect(parsePushConfirmation(missingCommitField)).toBeNull();

    expect(parsePushConfirmation(null)).toBeNull();
    expect(parsePushConfirmation("request")).toBeNull();
  });
});

/** 一份形状合法的审计页数据；字段名与 Rust 视图的 camelCase 一致。 */
function validAuditLog() {
  return {
    path: "/tmp/gitguard/audit.jsonl",
    retentionDays: 30,
    maxEntries: 2000,
    events: [
      {
        timestampEpochSecs: 1_790_000_000,
        timestamp: "2026-09-21T14:13:20Z",
        event: "confirmed",
        result: "allowed",
        reasonCode: "user_confirmed",
        channel: "desktop",
        repositoryPath: "/tmp/example",
        repositoryId: "repo-1",
        remoteName: "origin",
        remoteUrl: "https://***@example.com/team/example.git",
        requestId: "request-1",
        refCount: 1,
      },
    ],
    identityEvents: [
      {
        timestampEpochSecs: 1_790_000_100,
        timestamp: "2026-09-21T14:15:00Z",
        action: "identity_created",
        resultCode: "ok",
        targetLabel: "Work",
        targetId: "id-1",
        repositoryId: null,
      },
    ],
    configEvents: [
      {
        timestampEpochSecs: 1_790_000_300,
        timestamp: "2026-09-21T14:20:00Z",
        action: "emergency_push_changed",
        resultCode: "ok",
        targetLabel: null,
        targetId: null,
        repositoryId: null,
      },
    ],
    skippedLines: 0,
    truncated: false,
    loadError: null,
    configError: null,
    ipcError: null,
  };
}

describe("parseAuditLog", () => {
  it("accepts a complete payload and keeps already-redacted values", () => {
    const parsed = parseAuditLog(validAuditLog());

    expect(parsed?.events).toHaveLength(1);
    expect(parsed?.events[0]?.result).toBe("allowed");
    expect(parsed?.events[0]?.remoteUrl).toBe(
      "https://***@example.com/team/example.git",
    );
    expect(parsed?.retentionDays).toBe(30);
  });

  it("treats missing optional ids as absent instead of inventing them", () => {
    const payload = validAuditLog();
    delete (payload.events[0] as Record<string, unknown>).repositoryId;
    delete (payload.events[0] as Record<string, unknown>).requestId;

    const parsed = parseAuditLog(payload);

    expect(parsed?.events[0]?.repositoryId).toBeNull();
    expect(parsed?.events[0]?.requestId).toBeNull();
  });

  it("rejects optional fields that exist with the wrong type", () => {
    const wrongRepositoryId = validAuditLog();
    (wrongRepositoryId.events[0] as Record<string, unknown>).repositoryId = 42;
    expect(parseAuditLog(wrongRepositoryId)).toBeNull();

    const wrongRequestId = validAuditLog();
    (wrongRequestId.events[0] as Record<string, unknown>).requestId = {
      id: "request-1",
    };
    expect(parseAuditLog(wrongRequestId)).toBeNull();

    const wrongTargetLabel = validAuditLog();
    (wrongTargetLabel.identityEvents[0] as Record<string, unknown>).targetLabel =
      true;
    expect(parseAuditLog(wrongTargetLabel)).toBeNull();

    const wrongLoadError = validAuditLog();
    (wrongLoadError as Record<string, unknown>).loadError = 1;
    expect(parseAuditLog(wrongLoadError)).toBeNull();
  });

  it("rejects unknown event, result or channel codes", () => {
    const unknownEvent = validAuditLog();
    unknownEvent.events[0].event = "pushed";
    expect(parseAuditLog(unknownEvent)).toBeNull();

    const unknownResult = validAuditLog();
    unknownResult.events[0].result = "mirrored";
    expect(parseAuditLog(unknownResult)).toBeNull();

    const unknownChannel = validAuditLog();
    unknownChannel.events[0].channel = "email";
    expect(parseAuditLog(unknownChannel)).toBeNull();

    expect(parseAuditLog(null)).toBeNull();
    expect(parseAuditLog({ path: "/tmp/audit.jsonl" })).toBeNull();
  });

  it("parses identity change events and rejects unknown action codes", () => {
    const parsed = parseAuditLog(validAuditLog());

    expect(parsed?.identityEvents).toHaveLength(1);
    expect(parsed?.identityEvents[0]?.action).toBe("identity_created");
    expect(parsed?.identityEvents[0]?.repositoryId).toBeNull();

    const unknownAction = validAuditLog();
    unknownAction.identityEvents[0].action = "identity_pushed";
    expect(parseAuditLog(unknownAction)).toBeNull();

    // 身份事件数组本身缺失也是形状不对：不能只展示推送事件就当成完整日志。
    const withoutIdentityEvents = validAuditLog();
    delete (withoutIdentityEvents as Record<string, unknown>).identityEvents;
    expect(parseAuditLog(withoutIdentityEvents)).toBeNull();
  });

  it("parses configuration change events and defaults missing ones to empty", () => {
    const parsed = parseAuditLog(validAuditLog());

    expect(parsed?.configEvents).toHaveLength(1);
    expect(parsed?.configEvents[0]?.action).toBe("emergency_push_changed");
    expect(parsed?.configEvents[0]?.targetLabel).toBeNull();

    const unknownAction = validAuditLog();
    unknownAction.configEvents[0].action = "config_pushed";
    expect(parseAuditLog(unknownAction)).toBeNull();

    // 旧版后端不返回这个字段：按空列表处理，推送事件仍然可读。
    const withoutConfigEvents = validAuditLog();
    delete (withoutConfigEvents as Record<string, unknown>).configEvents;
    expect(parseAuditLog(withoutConfigEvents)?.configEvents).toEqual([]);

    // 显式传 null 属于形状不对，不能当成「没有配置变更」。
    const nullConfigEvents = validAuditLog();
    (nullConfigEvents as Record<string, unknown>).configEvents = null;
    expect(parseAuditLog(nullConfigEvents)).toBeNull();
  });
});

describe("parseIdentityConfig", () => {
  /** 一份形状合法的诊断结果。 */
  function validConfig() {
    return {
      status: "git_config_mismatch",
      expected: { name: "Ada Lovelace", email: "ada@example.com" },
      actual: { name: "Ada", email: "ada@example.com" },
      layers: [{ key: "user.email", value: "ada@example.com", scope: "local" }],
      envOverride: false,
      mismatch: true,
    };
  }

  it("accepts a complete diagnosis and keeps the source layers", () => {
    const parsed = parseIdentityConfig(validConfig());

    expect(parsed?.status).toBe("git_config_mismatch");
    expect(parsed?.layers[0]?.scope).toBe("local");
    expect(parsed?.mismatch).toBe(true);
  });

  it("treats a failed git read as indeterminate rather than healthy", () => {
    const unreadable = validConfig();
    unreadable.status = "indeterminate";
    unreadable.mismatch = false;
    (unreadable as Record<string, unknown>).actual = null;

    const parsed = parseIdentityConfig(unreadable);

    expect(parsed?.status).toBe("indeterminate");
    expect(parsed?.actual).toBeNull();
  });

  it("rejects unknown status codes and non-string identity fields", () => {
    const healthy = validConfig();
    healthy.status = "aligned_but_ignored";
    expect(parseIdentityConfig(healthy)).toBeNull();

    const numericName = validConfig();
    (numericName.expected as Record<string, unknown>).name = 42;
    expect(parseIdentityConfig(numericName)).toBeNull();

    const missingFlag = validConfig();
    delete (missingFlag as Record<string, unknown>).envOverride;
    expect(parseIdentityConfig(missingFlag)).toBeNull();

    expect(parseIdentityConfig(null)).toBeNull();
  });
});
