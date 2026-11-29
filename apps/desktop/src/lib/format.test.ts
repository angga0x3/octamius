import { describe, expect, it } from "vitest";

import { fuzzyScore, groupCode, parseTarget, sshCommand } from "./format";
import type { HostDto } from "./types";

function host(overrides: Partial<HostDto> = {}): HostDto {
  return {
    id: "h1",
    groupId: null,
    label: "prod-web-01",
    hostname: "10.20.1.11",
    port: 22,
    username: "deploy",
    authMethod: "key",
    keyId: null,
    tags: [],
    jumpHostIds: [],
    lastConnectedAt: null,
    ...overrides,
  };
}

describe("sshCommand", () => {
  it("keeps the default port implicit", () => {
    expect(sshCommand(host())).toBe("ssh deploy@10.20.1.11");
  });

  it("adds the port and the jump chain", () => {
    const jump = host({ id: "h2", hostname: "bastion.example.com" });
    expect(sshCommand(host({ port: 2222 }), [jump])).toBe(
      "ssh -p 2222 -J bastion.example.com deploy@10.20.1.11",
    );
  });

  it("includes a non default jump port", () => {
    const jump = host({ id: "h2", hostname: "bastion", port: 2200 });
    expect(sshCommand(host(), [jump])).toBe("ssh -J bastion:2200 deploy@10.20.1.11");
  });

  it("omits the user when none is configured", () => {
    expect(sshCommand(host({ username: null }))).toBe("ssh 10.20.1.11");
  });
});

describe("parseTarget", () => {
  it("parses user, host and port", () => {
    expect(parseTarget("kartika@10.0.0.5:2222")).toEqual({
      username: "kartika",
      hostname: "10.0.0.5",
      port: 2222,
    });
  });

  it("defaults to port 22", () => {
    expect(parseTarget("db.internal")).toEqual({ username: null, hostname: "db.internal", port: 22 });
  });

  it("strips brackets from IPv6 literals", () => {
    expect(parseTarget("[::1]:2200")?.hostname).toBe("::1");
  });

  it("rejects out of range ports and empty input", () => {
    expect(parseTarget("host:99999")).toBeNull();
    expect(parseTarget("   ")).toBeNull();
    expect(parseTarget("user@")).toBeNull();
  });
});

describe("fuzzyScore", () => {
  it("ranks a prefix match above a scattered match", () => {
    const prefix = fuzzyScore("web", "web-01");
    const scattered = fuzzyScore("web", "w-e-b-proxy");
    expect(prefix).toBeGreaterThan(scattered);
    expect(scattered).toBeGreaterThan(-1);
  });

  it("returns -1 when a character is missing", () => {
    expect(fuzzyScore("xyz", "prod-web-01")).toBe(-1);
  });

  it("matches everything for an empty query", () => {
    expect(fuzzyScore("", "anything")).toBe(0);
  });
});

describe("groupCode", () => {
  it("uses the first letter, uppercased", () => {
    expect(groupCode("production")).toBe("P");
    expect(groupCode("")).toBe("?");
  });
});