import { mount } from "@vue/test-utils";
import { describe, expect, it, vi } from "vitest";
import { toRaw } from "vue";
import { MOCK_ENTRIES } from "../api/mock";
import { ACTIONS_KEY, type UiActions } from "../composables/useActions";
import { type CategoryFilter, entryKey, groupEntries, type PortGroup } from "../composables/usePorts";
import type { PortEntry, WatchedPort } from "../types";
import PortTable from "./PortTable.vue";
import ProjectGroup from "./ProjectGroup.vue";

function spies(): UiActions {
  return {
    select: vi.fn(),
    inspect: vi.fn(),
    kill: vi.fn(),
    killGroup: vi.fn(),
    restart: vi.fn(),
    reap: vi.fn(),
    toggleGroup: vi.fn(),
    openInBrowser: vi.fn(),
    copyKill: vi.fn(),
    copyCommand: vi.fn(),
    copyStopCommand: vi.fn(),
    revealFolder: vi.fn(),
    watch: vi.fn(),
    hide: vi.fn(),
  };
}

/** The first three groups `groupEntries` makes from the mock entries. */
const threeGroups = (): PortGroup[] => {
  const groups = groupEntries(MOCK_ENTRIES).slice(0, 3);
  if (groups.length !== 3) throw new Error("expected three mock groups");
  return groups;
};

const free = (port: number, extra: Partial<WatchedPort> = {}): WatchedPort => ({
  port,
  protocol: "tcp",
  state: "free",
  pid: null,
  processName: null,
  project: null,
  sinceMs: 1_700_000_000_000,
  ...extra,
});

type Props = InstanceType<typeof PortTable>["$props"];

function mountTable(extra: Partial<Props> = {}, actions: UiActions = spies()) {
  return mount(PortTable, {
    props: {
      groups: [],
      collapsed: new Set<string>(),
      selectedKey: null,
      pending: new Set<number>(),
      loaded: true,
      query: "",
      category: "all",
      reasonFor: () => "Docker",
      collisions: new Set<number>(),
      freeRows: [],
      ...extra,
    },
    global: { provide: { [ACTIONS_KEY as symbol]: actions }, stubs: { ProjectGroup: true } },
  });
}

/** Every text one of the four empty states can show. */
const EMPTY_TEXTS = ["No ports match", "No watched ports.", "Nothing in this filter.", "No listening ports."];
const expectNoEmptyState = (wrapper: ReturnType<typeof mountTable>) => {
  for (const text of EMPTY_TEXTS) expect(wrapper.text()).not.toContain(text);
};

const freeSection = (wrapper: ReturnType<typeof mountTable>) => wrapper.find('[data-group="watching:free"]');
const freeRow = (wrapper: ReturnType<typeof mountTable>, port: number) =>
  wrapper.get(`[data-group="watching:free"] [data-port="${port}"]`);

describe("PortTable: frame and empty states", () => {
  it("is a grid labelled Listening ports, with the five column headings", () => {
    const wrapper = mountTable();
    const grid = wrapper.get("[role='grid']");
    expect(grid.attributes("aria-label")).toBe("Listening ports");
    const header = grid.get("[aria-hidden='true']");
    expect(header.findAll("span").map((s) => s.text())).toEqual([
      "Port",
      "Process",
      "Status",
      "Memory",
      "Uptime",
      "",
    ]);
  });

  it("shows no empty state, no group and no free row before the first poll", () => {
    for (const category of ["all", "watching", "dev"] as CategoryFilter[]) {
      const empty = mountTable({ loaded: false, category });
      expectNoEmptyState(empty);
      expect(empty.text()).not.toContain("Start a dev server");
    }
    const searching = mountTable({ loaded: false, query: "vite" });
    expectNoEmptyState(searching);

    const full = mountTable({
      loaded: false,
      groups: threeGroups(),
      freeRows: [free(3000)],
      category: "watching",
    });
    expectNoEmptyState(full);
    expect(full.findAllComponents(ProjectGroup)).toHaveLength(0);
    expect(freeSection(full).exists()).toBe(false);
  });

  it("quotes the trimmed query when a search matches nothing, under any filter", () => {
    for (const category of ["all", "watching", "dev"] as CategoryFilter[]) {
      const wrapper = mountTable({ query: "  vite ", category });
      expect(wrapper.text()).toContain("No ports match “vite”.");
      expect(wrapper.text()).toContain("Esc clears the search.");
      expect(wrapper.text()).not.toContain("No watched ports.");
      expect(wrapper.text()).not.toContain("No listening ports.");
      expect(wrapper.text()).not.toContain("Nothing in this filter.");
    }
  });

  it("falls through a blank query to the filter's empty state", () => {
    const wrapper = mountTable({ query: "   ", category: "all" });
    expect(wrapper.text()).toContain("No listening ports.");
    expect(wrapper.text()).not.toContain("No ports match");
    const watching = mountTable({ query: "   ", category: "watching" });
    expect(watching.text()).toContain("No watched ports.");
    expect(watching.text()).not.toContain("No ports match");
    const dev = mountTable({ query: "   ", category: "dev" });
    expect(dev.text()).toContain("Nothing in this filter.");
    expect(dev.text()).not.toContain("No ports match");
  });

  it("says No watched ports. under the watching filter", () => {
    const wrapper = mountTable({ category: "watching" });
    expect(wrapper.text()).toContain("No watched ports.");
    expect(wrapper.text()).not.toContain("Nothing in this filter.");
  });

  it("says Nothing in this filter. under another filter", () => {
    const wrapper = mountTable({ category: "dev" });
    expect(wrapper.text()).toContain("Nothing in this filter.");
    expect(wrapper.text()).not.toContain("No listening ports.");
  });

  it("says No listening ports. under all", () => {
    const wrapper = mountTable({ category: "all" });
    expect(wrapper.text()).toContain("No listening ports.");
    expect(wrapper.text()).toContain("Start a dev server and it will appear here.");
    expect(wrapper.text()).not.toContain("Nothing in this filter.");
  });
});

describe("PortTable: groups", () => {
  it("renders one ProjectGroup per group, in order, passing collapsed and the other props", () => {
    const groups = threeGroups();
    const [first, second, third] = groups as [PortGroup, PortGroup, PortGroup];
    const collapsed = new Set([second.key]);
    const selectedKey = entryKey(first.entries[0] as PortEntry);
    const pending = new Set([first.pids[0] as number]);
    const reasonFor = (e: PortEntry) => `reason ${e.port}`;
    const collisions = new Set([3000]);
    const wrapper = mountTable({ groups, collapsed, selectedKey, pending, reasonFor, collisions });

    const rendered = wrapper.findAllComponents(ProjectGroup);
    expect(rendered).toHaveLength(3);
    expect(rendered.map((g) => g.props("group").key)).toEqual([first.key, second.key, third.key]);
    expect(rendered.map((g) => g.props("collapsed"))).toEqual([false, true, false]);
    // Props arrive as reactive proxies: toRaw gives back the very object that was passed.
    for (const g of rendered) {
      expect(g.props("selectedKey")).toBe(selectedKey);
      expect(toRaw(g.props("pending"))).toBe(pending);
      expect(g.props("reasonFor")).toBe(reasonFor);
      expect(toRaw(g.props("collisions"))).toBe(collisions);
    }
    expectNoEmptyState(wrapper);
  });
});

describe("PortTable: free rows", () => {
  it("has no Free section without free rows", () => {
    expect(freeSection(mountTable({ category: "watching" })).exists()).toBe(false);
  });

  it('counts "1 port" for one free row and "2 ports" for two', () => {
    const one = mountTable({ category: "watching", freeRows: [free(3000)] });
    // The count is the last span of the section's header, the section's first child div.
    expect(freeSection(one).get(":scope > div:first-child > span:last-child").text()).toBe("1 port");
    const two = mountTable({ category: "watching", freeRows: [free(3000), free(5353, { protocol: "udp" })] });
    expect(freeSection(two).get(":scope > div:first-child > span:last-child").text()).toBe("2 ports");
  });

  it("shows each port, udp only for udp, — free — on every row and · was <name> only with a name", () => {
    const rows = [free(3000, { processName: "node" }), free(5353, { protocol: "udp" })];
    const wrapper = mountTable({ category: "watching", freeRows: rows });

    const tcpRow = freeRow(wrapper, 3000);
    const udpRow = freeRow(wrapper, 5353);
    expect(tcpRow.attributes("data-port")).toBe("3000");
    expect(udpRow.attributes("data-port")).toBe("5353");
    expect(tcpRow.text()).toContain("3000");
    expect(udpRow.text()).toContain("5353");

    expect(tcpRow.text()).not.toContain("udp");
    expect(udpRow.text()).toContain("udp");

    expect(tcpRow.text()).toContain("— free —");
    expect(udpRow.text()).toContain("— free —");
    expect(tcpRow.text()).toContain("· was node");
    expect(udpRow.text()).not.toContain("· was");
  });

  it("calls watch once with the row's WatchedPort on Stop watching", async () => {
    const actions = spies();
    const named = free(3000, { processName: "node" });
    const other = free(8080);
    const wrapper = mountTable({ category: "watching", freeRows: [named, other] }, actions);

    await freeRow(wrapper, 3000).get('[data-action="unwatch"]').trigger("click");
    expect(actions.watch).toHaveBeenCalledTimes(1);
    expect(actions.watch).toHaveBeenCalledWith(named);
    // The row object is a reactive proxy of the one passed in freeRows: toRaw must give it back.
    expect(toRaw(vi.mocked(actions.watch).mock.calls[0]?.[0])).toBe(named);
  });

  it("shows no empty state when there are free rows but no groups", () => {
    const wrapper = mountTable({ category: "watching", groups: [], freeRows: [free(3000)] });
    expectNoEmptyState(wrapper);
    expect(freeSection(wrapper).exists()).toBe(true);
  });
});
