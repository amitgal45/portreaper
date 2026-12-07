import { mount } from "@vue/test-utils";
import { describe, expect, it } from "vitest";
import { formatBytes, formatTime } from "../lib/format";
import type { EventKind, TasklineEvent } from "../types";
import TasklineView from "./TasklineView.vue";

const MB = 1024 * 1024;

/** One event with every field set; `overrides` changes what a test is about. */
const event = (overrides: Partial<TasklineEvent> = {}): TasklineEvent => ({
  id: 1,
  atMs: Date.UTC(2026, 11, 7, 9, 30, 15),
  kind: "portFreed",
  port: 3000,
  protocol: "tcp",
  pid: 41234,
  processName: "node",
  project: "shop-api",
  memoryBytes: 412 * MB,
  durationMs: 180,
  message: "Freed port 3000 from node (41234).",
  relaunchable: true,
  ...overrides,
});

/** shop-api on :3000, freed, relaunchable. */
const freed = () => event();
/** A refused kill on :5432, no project, not relaunchable. */
const refused = () =>
  event({
    id: 2,
    atMs: Date.UTC(2026, 11, 7, 9, 31, 2),
    kind: "refused",
    port: 5432,
    pid: 812,
    processName: "postgres",
    project: null,
    memoryBytes: 96 * MB,
    durationMs: 3,
    message: "Refused to kill postgres (812): it started after you looked.",
    relaunchable: false,
  });

function mountView(extra: Partial<InstanceType<typeof TasklineView>["$props"]> = {}) {
  return mount(TasklineView, {
    props: {
      events: [],
      loaded: true,
      relaunching: new Set<number>(),
      canRelaunch: (e: TasklineEvent) => e.relaunchable,
      ...extra,
    },
  });
}

const feedOf = (wrapper: ReturnType<typeof mountView>) => wrapper.get("[role='feed']");
const articlesOf = (wrapper: ReturnType<typeof mountView>) => feedOf(wrapper).findAll("article");
/** The two lines of a card's body: the badge and message, then the meta line. */
const linesOf = (article: ReturnType<typeof articlesOf>[number]) => {
  const [head, meta, ...rest] = article.findAll(".min-w-0 > div");
  if (!head || !meta || rest.length > 0) throw new Error("expected two lines in the card");
  return { head, meta };
};
const relaunchOf = (article: ReturnType<typeof articlesOf>[number]) => article.find("button");

describe("TasklineView", () => {
  it('is a feed labelled "Taskline" that holds nothing while not loaded', () => {
    const wrapper = mountView({ loaded: false, events: [freed()] });
    const feed = feedOf(wrapper);
    expect(feed.attributes("aria-label")).toBe("Taskline");
    expect(feed.findAll("article")).toHaveLength(0);
    expect(feed.text()).not.toContain("Nothing yet.");
  });

  it('shows "Nothing yet." when loaded with no events, and no empty state when there are events', () => {
    const empty = mountView({ events: [] });
    expect(articlesOf(empty)).toHaveLength(0);
    expect(feedOf(empty).text()).toContain("Nothing yet.");

    const full = mountView({ events: [freed()] });
    expect(articlesOf(full)).toHaveLength(1);
    expect(feedOf(full).text()).not.toContain("Nothing yet.");
  });

  it("renders one article per event, in the given order, with data-event and data-kind", () => {
    const events = [refused(), freed(), event({ id: 7, kind: "relaunched" })];
    const articles = articlesOf(mountView({ events }));
    expect(articles.map((a) => [a.attributes("data-event"), a.attributes("data-kind")])).toEqual([
      ["2", "refused"],
      ["1", "portFreed"],
      ["7", "relaunched"],
    ]);
  });

  it("shows the time, the message, and RAM · duration · project when the event has a project", () => {
    const e = freed();
    const [article] = articlesOf(mountView({ events: [e] }));
    if (!article) throw new Error("no article");
    const { head, meta } = linesOf(article);
    expect(article.get("time").text()).toBe(formatTime(e.atMs));
    expect(head.findAll("span")[1]?.text()).toBe("Freed port 3000 from node (41234).");
    expect(meta.text()).toBe(`RAM: ${formatBytes(e.memoryBytes)} · ${e.durationMs} ms · shop-api`);
    expect(meta.text()).toBe("RAM: 412 MB · 180 ms · shop-api");
  });

  it("leaves the project out of the meta line when the event has none", () => {
    const e = refused();
    const [article] = articlesOf(mountView({ events: [e] }));
    if (!article) throw new Error("no article");
    const { head, meta } = linesOf(article);
    expect(article.get("time").text()).toBe(formatTime(e.atMs));
    expect(head.findAll("span")[1]?.text()).toBe(
      "Refused to kill postgres (812): it started after you looked.",
    );
    expect(meta.text()).toBe(`RAM: ${formatBytes(e.memoryBytes)} · ${e.durationMs} ms`);
    expect(meta.text()).toBe("RAM: 96 MB · 3 ms");
  });

  const BADGE_LABELS: [EventKind, string][] = [
    ["portFreed", "PORT FREED"],
    ["forceKilled", "FORCE KILLED"],
    ["zombieReaped", "ZOMBIE REAPED"],
    ["collisionResolved", "COLLISION RESOLVED"],
    ["relaunched", "RELAUNCHED"],
    ["refused", "REFUSED"],
    ["failed", "FAILED"],
  ];

  it.each(BADGE_LABELS)("labels a %s event %s", (kind, label) => {
    const [article] = articlesOf(mountView({ events: [event({ kind })] }));
    if (!article) throw new Error("no article");
    expect(article.attributes("data-kind")).toBe(kind);
    expect(linesOf(article).head.findAll("span")[0]?.text()).toBe(label);
  });

  it("shows Relaunch only where canRelaunch is true, and its click emits relaunch with the id", async () => {
    const wrapper = mountView({ events: [freed(), refused()] });
    const [yes, no] = articlesOf(wrapper);
    if (!yes || !no) throw new Error("expected two articles");
    expect(relaunchOf(no).exists()).toBe(false);
    const button = relaunchOf(yes);
    expect(button.exists()).toBe(true);
    expect(button.text()).toBe("Relaunch");

    await button.trigger("click");
    expect(wrapper.emitted("relaunch")).toEqual([[1]]);
  });

  it("asks canRelaunch, not the event's own flag", () => {
    const wrapper = mountView({ events: [freed(), refused()], canRelaunch: (e) => e.id === 2 });
    const [first, second] = articlesOf(wrapper);
    if (!first || !second) throw new Error("expected two articles");
    expect(relaunchOf(first).exists()).toBe(false);
    expect(relaunchOf(second).exists()).toBe(true);
  });

  it("disables Relaunch and shows the spinner instead of RotateCw while the id is relaunching", () => {
    const wrapper = mountView({ events: [freed(), event({ id: 3 })], relaunching: new Set([1]) });
    const [busy, idle] = articlesOf(wrapper);
    if (!busy || !idle) throw new Error("expected two articles");

    const busyButton = busy.get("button");
    expect(busyButton.attributes("disabled")).toBeDefined();
    expect(busyButton.findAll("svg")).toHaveLength(1);
    expect(busyButton.find("svg.lucide-loader-circle").exists()).toBe(true);
    expect(busyButton.find("svg.lucide-loader-circle").classes()).toContain("animate-spin");
    expect(busyButton.find("svg.lucide-rotate-cw").exists()).toBe(false);

    const idleButton = idle.get("button");
    expect(idleButton.attributes("disabled")).toBeUndefined();
    expect(idleButton.findAll("svg")).toHaveLength(1);
    expect(idleButton.find("svg.lucide-rotate-cw").exists()).toBe(true);
    expect(idleButton.find("svg.lucide-loader-circle").exists()).toBe(false);
    expect(idleButton.find("svg.animate-spin").exists()).toBe(false);
  });
});
