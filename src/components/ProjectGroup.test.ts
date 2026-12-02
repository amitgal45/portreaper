import { mount } from "@vue/test-utils";
import { describe, expect, it, vi } from "vitest";
import { MOCK_ENTRIES } from "../api/mock";
import { ACTIONS_KEY, type UiActions } from "../composables/useActions";
import { entryKey, groupEntries, type PortGroup } from "../composables/usePorts";
import type { PortEntry } from "../types";
import PortRow from "./PortRow.vue";
import ProjectGroup from "./ProjectGroup.vue";

const byPort = (port: number): PortEntry => {
  const e = MOCK_ENTRIES.find((x) => x.port === port);
  if (!e) throw new Error(`no mock entry on ${port}`);
  return e;
};

/** The one group `groupEntries` makes from the given entries. */
const groupOf = (entries: PortEntry[]): PortGroup => {
  const [group, ...rest] = groupEntries(entries);
  if (!group || rest.length > 0) throw new Error("expected exactly one group");
  return group;
};

/** shop-api on :3000: one entry, branch feature/cart, not protected. */
const shopApi = () => groupOf([byPort(3000)]);
/** postgres:16 on :5432 and :5433: two protected entries, no branch. */
const postgres = () => groupOf([byPort(5432), byPort(5433)]);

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

function mountGroup(
  group: PortGroup,
  actions: UiActions = spies(),
  extra: Partial<InstanceType<typeof ProjectGroup>["$props"]> = {},
) {
  return mount(ProjectGroup, {
    props: {
      group,
      collapsed: false,
      selectedKey: null,
      pending: new Set<number>(),
      reasonFor: () => "Docker",
      collisions: new Set<number>(),
      ...extra,
    },
    global: { provide: { [ACTIONS_KEY as symbol]: actions }, stubs: { PortRow: true } },
  });
}

const headerButton = (wrapper: ReturnType<typeof mountGroup>) => wrapper.get("button[aria-expanded]");
/** The texts in the header button: the name, then the branch when there is one. */
const headerTexts = (wrapper: ReturnType<typeof mountGroup>) =>
  headerButton(wrapper)
    .findAll("span")
    .map((s) => s.text());
const killAll = (wrapper: ReturnType<typeof mountGroup>) => {
  const button = wrapper.findAll("button").find((b) => b.text() === "Kill all");
  if (!button) throw new Error("no Kill all button");
  return button;
};

describe("ProjectGroup", () => {
  it("shows the name, the branch only when the group has one, and the key as data-group", () => {
    const withBranch = mountGroup(shopApi());
    expect(withBranch.get("section").attributes("data-group")).toBe("p:shop-api");
    expect(headerTexts(withBranch)).toEqual(["shop-api", "feature/cart"]);

    const noBranch = mountGroup(postgres());
    expect(noBranch.get("section").attributes("data-group")).toBe("p:postgres:16");
    expect(headerTexts(noBranch)).toEqual(["postgres:16"]);
  });

  it('counts "1 port" for one entry and "2 ports" for two, by entry and not by pid', () => {
    expect(mountGroup(shopApi()).get(".tabular-nums").text()).toBe("1 port");
    expect(mountGroup(postgres()).get(".tabular-nums").text()).toBe("2 ports");

    const onePidTwoPorts = groupOf([byPort(5432), { ...byPort(5432), port: 5434 }]);
    expect(onePidTwoPorts.pids).toHaveLength(1);
    expect(mountGroup(onePidTwoPorts).get(".tabular-nums").text()).toBe("2 ports");
  });

  it("shows the Lock and the asks-first title only for a protected group", () => {
    const open = mountGroup(shopApi());
    expect(open.find("[aria-label='protected']").exists()).toBe(false);
    expect(killAll(open).attributes("title")).toBe("Kill every process in this group · ⌥ to force");

    const guarded = mountGroup(postgres());
    const lock = headerButton(guarded).find("[aria-label='protected']");
    expect(lock.exists()).toBe(true);
    expect(lock.element.tagName.toLowerCase()).toBe("svg");
    expect(killAll(guarded).attributes("title")).toBe("Kill every process in this group (asks first)");
  });

  it("sets aria-expanded from collapsed and toggles the group by key on click", async () => {
    const actions = spies();
    const group = shopApi();
    expect(headerButton(mountGroup(group, actions)).attributes("aria-expanded")).toBe("true");

    const wrapper = mountGroup(group, actions, { collapsed: true });
    expect(headerButton(wrapper).attributes("aria-expanded")).toBe("false");
    await headerButton(wrapper).trigger("click");
    expect(actions.toggleGroup).toHaveBeenCalledTimes(1);
    expect(actions.toggleGroup).toHaveBeenCalledWith("p:shop-api");
  });

  it("kills the group on Kill all, forcing with ⌥, without toggling it", async () => {
    const actions = spies();
    const group = postgres();
    const wrapper = mountGroup(group, actions);
    const outer = vi.fn();
    wrapper.element.addEventListener("click", outer);

    await killAll(wrapper).trigger("click");
    await killAll(wrapper).trigger("click", { altKey: true });

    expect(outer).not.toHaveBeenCalled();
    expect(actions.killGroup).toHaveBeenCalledTimes(2);
    expect(actions.killGroup).toHaveBeenNthCalledWith(1, group, false);
    expect(actions.killGroup).toHaveBeenNthCalledWith(2, group, true);
    expect(actions.toggleGroup).not.toHaveBeenCalled();
  });

  it("renders one PortRow per entry, in order, with selected, pending, reason and collision", () => {
    const entries = [byPort(3000), byPort(5432), byPort(5173)];
    const group: PortGroup = { ...shopApi(), entries, pids: entries.map((e) => e.pid) };
    const reasonFor = vi.fn((e: PortEntry) => `reason ${e.port}`);
    const wrapper = mountGroup(group, spies(), {
      selectedKey: entryKey(byPort(5432)),
      pending: new Set([byPort(3000).pid]),
      reasonFor,
      collisions: new Set([5173]),
    });

    const rows = wrapper.findAllComponents(PortRow);
    expect(rows.map((r) => r.props())).toEqual([
      { entry: entries[0], selected: false, pending: true, reason: null, collision: false },
      { entry: entries[1], selected: true, pending: false, reason: "reason 5432", collision: false },
      { entry: entries[2], selected: false, pending: false, reason: null, collision: true },
    ]);
    expect(reasonFor).toHaveBeenCalledTimes(1);
    expect(reasonFor).toHaveBeenCalledWith(entries[1]);
  });

  it("renders no PortRow while collapsed", () => {
    const wrapper = mountGroup(postgres(), spies(), { collapsed: true });
    expect(wrapper.findAllComponents(PortRow)).toHaveLength(0);
    expect(wrapper.find("[role='rowgroup']").exists()).toBe(false);
  });
});
