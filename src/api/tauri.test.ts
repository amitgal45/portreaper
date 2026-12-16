/// <reference types="node" />
import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { DEFAULT_SETTINGS, type KillRequest, type KillTarget, type Settings } from "../types";
import { tauriApi } from "./tauri";

const { invoke } = vi.hoisted(() => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => ({ invoke }));

beforeEach(() => {
  invoke.mockReset();
});

const req: KillRequest = { pid: 4242, force: false, startedAt: 1_700_000_000 };
const targets: KillTarget[] = [{ pid: 4242, startedAt: 1_700_000_000, confirmed: false }];
const settings: Settings = { ...DEFAULT_SETTINGS, onboardingDone: true };

interface Row {
  method: keyof typeof tauriApi;
  call: () => Promise<unknown>;
  command: string;
  /** `undefined`: `invoke` gets no second argument. */
  args?: Record<string, unknown>;
}

/** One row per `tauriApi` method. Names and keys are literals; the parity block ties them to Rust. */
const rows: Row[] = [
  { method: "listPorts", call: () => tauriApi.listPorts(), command: "list_ports" },
  {
    method: "killProcess",
    call: () => tauriApi.killProcess(req),
    command: "kill_process",
    args: { request: req },
  },
  {
    method: "freePort",
    call: () => tauriApi.freePort(3000, true, targets),
    command: "free_port",
    args: { port: 3000, force: true, expected: targets },
  },
  { method: "appVersion", call: () => tauriApi.appVersion(), command: "app_version" },
  { method: "processTree", call: () => tauriApi.processTree(42), command: "process_tree", args: { pid: 42 } },
  { method: "tasklineEvents", call: () => tauriApi.tasklineEvents(), command: "taskline_events" },
  { method: "clearTaskline", call: () => tauriApi.clearTaskline(), command: "clear_taskline" },
  { method: "relaunch", call: () => tauriApi.relaunch(7), command: "relaunch", args: { eventId: 7 } },
  { method: "reapZombies", call: () => tauriApi.reapZombies(), command: "reap_zombies" },
  { method: "checkForUpdates", call: () => tauriApi.checkForUpdates(), command: "check_for_updates" },
  { method: "installUpdate", call: () => tauriApi.installUpdate(), command: "install_update" },
  { method: "getSettings", call: () => tauriApi.getSettings(), command: "get_settings" },
  {
    method: "setSettings",
    call: () => tauriApi.setSettings(settings),
    command: "set_settings",
    args: { settings },
  },
  { method: "watchedPorts", call: () => tauriApi.watchedPorts(), command: "watched_ports" },
  {
    method: "watchPort",
    call: () => tauriApi.watchPort(8080, "tcp"),
    command: "watch_port",
    args: { port: 8080, protocol: "tcp" },
  },
  {
    method: "unwatchPort",
    call: () => tauriApi.unwatchPort(8080, "tcp"),
    command: "unwatch_port",
    args: { port: 8080, protocol: "tcp" },
  },
];

describe("tauriApi calls", () => {
  it("has one row per tauriApi method", () => {
    expect(Object.keys(tauriApi).sort()).toEqual(rows.map((r) => r.method).sort());
  });

  it.each(rows)("$method invokes $command with its exact arguments", async ({ call, command, args }) => {
    await call();
    expect(invoke).toHaveBeenCalledTimes(1);
    if (args === undefined) {
      expect(invoke.mock.calls[0]).toEqual([command]);
    } else {
      expect(invoke).toHaveBeenCalledWith(command, args);
      expect(invoke.mock.calls[0]).toHaveLength(2);
    }
  });
});

describe("tauriApi results", () => {
  it.each(rows)("$method resolves with what invoke resolved", async ({ method, call }) => {
    const sentinel = { sentinel: method };
    invoke.mockResolvedValueOnce(sentinel);
    await expect(call()).resolves.toBe(sentinel);
  });

  it.each(rows)("$method rejects with what invoke rejected", async ({ method, call }) => {
    const err = new Error(`${method} failed`);
    invoke.mockRejectedValueOnce(err);
    await expect(call()).rejects.toBe(err);
  });
});

// Vitest runs from the project root; import.meta.url is rewritten under happy-dom, so anchor on cwd.
const commandsRs = readFileSync(resolve(process.cwd(), "src-tauri/src/commands.rs"), "utf8");

const camel = (snake: string) => snake.replace(/_([a-z0-9])/g, (_, c: string) => c.toUpperCase());

/** Every `#[tauri::command]` fn: its name and its params minus `app`, in camelCase. */
const rustCommands = new Map(
  [...commandsRs.matchAll(/#\[tauri::command\]\s*pub (?:async )?fn (\w+)\(([^)]*)\)/g)].map(
    ([, name, params]) => [
      name,
      // Assumes no comma inside a param type (generics, tuples). Injected params other than
      // `app` (State, Window) would count as keys.
      params
        .split(",")
        .map((p) => p.trim())
        .filter((p) => p !== "")
        .map((p) => p.split(":")[0].trim())
        .filter((p) => p !== "app")
        .map(camel)
        .sort(),
    ],
  ),
);

/** What each method really sends: the command name and the sorted arg keys. */
async function observed(): Promise<Map<string, string[]>> {
  const seen = new Map<string, string[]>();
  for (const { call } of rows) {
    invoke.mockReset();
    await call();
    const [name, args] = invoke.mock.calls[0] as [string, Record<string, unknown>?];
    expect(seen.has(name), `two methods invoke ${name}`).toBe(false);
    seen.set(name, Object.keys(args ?? {}).sort());
  }
  return seen;
}

describe("parity with src-tauri/src/commands.rs", () => {
  it("finds exactly 16 commands", () => {
    expect(rustCommands.size).toBe(16);
    // Every attribute, in any form, must be one the parser read: no command is skipped silently.
    expect(commandsRs.match(/#\[tauri::command\b/g)?.length).toBe(rustCommands.size);
  });

  it("names the same commands as tauriApi", async () => {
    const rust = [...rustCommands.keys()].sort();
    expect(rows.map((r) => r.command).sort()).toEqual(rust);
    expect([...(await observed()).keys()].sort()).toEqual(rust);
  });

  it("sends each command's params, minus app, in camelCase", async () => {
    for (const { command, args } of rows) {
      expect(Object.keys(args ?? {}).sort(), command).toEqual(rustCommands.get(command));
    }
    for (const [command, keys] of await observed()) {
      expect(keys, command).toEqual(rustCommands.get(command));
    }
  });
});
