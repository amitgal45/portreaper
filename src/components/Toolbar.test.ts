import { mount } from "@vue/test-utils";
import { afterEach, describe, expect, it } from "vitest";
import { formatBytes } from "../lib/format";
import type { View } from "./Sidebar.vue";
import Toolbar from "./Toolbar.vue";

const MB = 1024 * 1024;

function mountToolbar(extra: Partial<InstanceType<typeof Toolbar>["$props"]> = {}, attach = false) {
  return mount(Toolbar, {
    props: {
      view: "studio" as View,
      zombies: 0,
      zombieMemoryBytes: 0,
      eventCount: 0,
      query: "",
      ...extra,
    },
    ...(attach ? { attachTo: document.body } : {}),
  });
}

type Wrapper = ReturnType<typeof mountToolbar>;

const searchOf = (wrapper: Wrapper) => wrapper.find("input[aria-label='Search ports']");
const clearSearchOf = (wrapper: Wrapper) => wrapper.find("button[aria-label='Clear search']");
const kbdTexts = (wrapper: Wrapper) => wrapper.findAll("kbd").map((k) => k.text());
const reapOf = (wrapper: Wrapper) => wrapper.find("button[data-action='reap']");
/** The taskline's Clear button: the only button whose text is "Clear". */
const clearOf = (wrapper: Wrapper) => {
  const buttons = wrapper.findAll("button").filter((b) => b.text() === "Clear");
  if (buttons.length !== 1) throw new Error(`expected one Clear button, found ${buttons.length}`);
  return buttons[0];
};

/** The non-studio values of `View` (Sidebar.vue): both render the taskline branch. */
const NON_STUDIO: View[] = ["taskline", "settings"];

describe("Toolbar, studio view: search", () => {
  it("shows the query in the search field and emits update:query as the user types", async () => {
    const wrapper = mountToolbar({ query: "shop" });
    const input = searchOf(wrapper);
    expect(input.exists()).toBe(true);
    expect((input.element as HTMLInputElement).value).toBe("shop");

    await input.setValue("shop-api");
    expect(wrapper.emitted("update:query")).toEqual([["shop-api"]]);
  });

  it("with an empty query shows the ⌘F hint and no Clear search button", () => {
    const wrapper = mountToolbar({ query: "" });
    expect(kbdTexts(wrapper)).toContain("⌘F");
    expect(clearSearchOf(wrapper).exists()).toBe(false);
  });

  it("with a query shows Clear search instead of the ⌘F hint; its click sets the query to empty", async () => {
    const wrapper = mountToolbar({ query: "vite" });
    expect(kbdTexts(wrapper)).not.toContain("⌘F");
    const button = clearSearchOf(wrapper);
    expect(button.exists()).toBe(true);

    await button.trigger("click");
    expect(wrapper.emitted("update:query")).toEqual([[""]]);
  });
});

describe("Toolbar, the ⌘⇧K Quick kill hint", () => {
  it.each<View>(["studio", ...NON_STUDIO])("is rendered in the %s view", (view) => {
    const wrapper = mountToolbar({ view });
    expect(kbdTexts(wrapper)).toContain("⌘⇧K");
    expect(wrapper.text()).toContain("Quick kill");
  });
});

describe("Toolbar, studio view: Reap", () => {
  it.each([
    [0, "Reap 0 zombies"],
    [1, "Reap 1 zombie"],
    [3, "Reap 3 zombies"],
  ])("at %i zombies reads %s", (zombies, label) => {
    const wrapper = mountToolbar({ zombies, zombieMemoryBytes: 412 * MB });
    expect(reapOf(wrapper).text()).toBe(label);
  });

  it("is disabled at 0 zombies, with the nothing-to-reap title", () => {
    const reap = reapOf(mountToolbar({ zombies: 0, zombieMemoryBytes: 0 }));
    expect(reap.attributes("disabled")).toBeDefined();
    expect(reap.attributes("title")).toBe("No lost-terminal servers right now");
  });

  it.each([1, 3])("is enabled at %i zombies, its title naming the memory it gives back", (zombies) => {
    const bytes = 412 * MB;
    const reap = reapOf(mountToolbar({ zombies, zombieMemoryBytes: bytes }));
    expect(reap.attributes("disabled")).toBeUndefined();
    expect(reap.attributes("title")).toBe(
      `Kill every dev server whose terminal is gone (${formatBytes(bytes)} back)`,
    );
  });

  it("emits reap once on click, and not clear", async () => {
    const wrapper = mountToolbar({ zombies: 2, zombieMemoryBytes: 96 * MB });
    await reapOf(wrapper).trigger("click");
    expect(wrapper.emitted("reap")).toEqual([[]]);
    expect(wrapper.emitted("clear")).toBeUndefined();
  });
});

describe.each(NON_STUDIO)("Toolbar, %s view (the taskline branch)", (view) => {
  it("has no search field and no Reap button", () => {
    const wrapper = mountToolbar({ view, zombies: 3, eventCount: 5 });
    expect(searchOf(wrapper).exists()).toBe(false);
    expect(reapOf(wrapper).exists()).toBe(false);
  });

  it.each([
    [0, "0 events this session"],
    [1, "1 event this session"],
    [5, "5 events this session"],
  ])("at %i events reads %s", (eventCount, line) => {
    const wrapper = mountToolbar({ view, eventCount });
    expect(wrapper.text()).toContain(line);
  });

  it("Clear is disabled at 0 events and enabled above", () => {
    expect(clearOf(mountToolbar({ view, eventCount: 0 })).attributes("disabled")).toBeDefined();
    expect(clearOf(mountToolbar({ view, eventCount: 1 })).attributes("disabled")).toBeUndefined();
  });

  it("emits clear once on Clear's click, and not reap", async () => {
    const wrapper = mountToolbar({ view, eventCount: 5 });
    await clearOf(wrapper).trigger("click");
    expect(wrapper.emitted("clear")).toEqual([[]]);
    expect(wrapper.emitted("reap")).toBeUndefined();
  });
});

describe("Toolbar, the exposed focus()", () => {
  let wrapper: Wrapper | undefined;
  afterEach(() => {
    wrapper?.unmount();
    wrapper = undefined;
  });

  it('focus() (default "all") focuses the field and selects the whole text', async () => {
    wrapper = mountToolbar({ query: "shop-api" }, true);
    const input = searchOf(wrapper).element as HTMLInputElement;
    input.setSelectionRange(3, 3);
    input.blur();
    expect(document.activeElement).not.toBe(input);

    await wrapper.vm.focus();
    expect(document.activeElement).toBe(input);
    expect(input.selectionStart).toBe(0);
    expect(input.selectionEnd).toBe("shop-api".length);
  });

  it('focus("end") focuses the field with the caret after the text', async () => {
    wrapper = mountToolbar({ query: "shop-api" }, true);
    const input = searchOf(wrapper).element as HTMLInputElement;
    input.setSelectionRange(0, 3);
    input.blur();
    expect(document.activeElement).not.toBe(input);

    await wrapper.vm.focus("end");
    expect(document.activeElement).toBe(input);
    expect(input.selectionStart).toBe("shop-api".length);
    expect(input.selectionEnd).toBe("shop-api".length);
  });
});
