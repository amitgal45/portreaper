import { mount } from "@vue/test-utils";
import { TooltipProvider } from "reka-ui";
import { afterEach, describe, expect, it } from "vitest";
import { defineComponent, h, nextTick } from "vue";
import HintTooltip from "./HintTooltip.vue";

const TEXT = "Stop the process on this port";
const NEW_TEXT = "Free port 5173 by killing its process";

/**
 * HintTooltip needs a TooltipProvider above it (HintTooltip.vue:2). The host div is ours, not
 * HintTooltip's, so the slotted button's parent must be that div (as-child adds no element).
 */
const Host = defineComponent({
  props: { text: { type: String, required: true } },
  setup(props) {
    return () =>
      h("div", { "data-testid": "host" }, [
        h(TooltipProvider, { delayDuration: 0 }, () => [
          h(HintTooltip, { text: props.text }, () => [h("button", { type: "button" }, "Kill")]),
        ]),
      ]);
  },
});

function mountHint(text = TEXT) {
  return mount(Host, { props: { text }, attachTo: document.body });
}

type Wrapper = ReturnType<typeof mountHint>;

let wrapper: Wrapper | undefined;
afterEach(() => {
  wrapper?.unmount();
  wrapper = undefined;
});

const hostOf = (w: Wrapper) => w.find("[data-testid='host']").element as HTMLElement;
const triggerOf = (w: Wrapper) => w.find("button").element as HTMLButtonElement;
const bodyText = () => document.body.textContent ?? "";

/**
 * The text the tooltip shows: its content element, without reka's visually hidden role="tooltip"
 * copy. reka-ui 2.11 builds that copy from a computed on the content element, which does not
 * recompute when only the text changes, so after a new `text` it still holds the old one.
 */
function shownText() {
  const content = document.body.querySelector("[role='tooltip']")?.parentElement;
  if (!content) throw new Error("no open tooltip content in the document");
  const copy = content.cloneNode(true) as HTMLElement;
  copy.querySelector("[role='tooltip']")?.remove();
  return (copy.textContent ?? "").trim();
}

async function open(w: Wrapper) {
  triggerOf(w).focus();
  await nextTick();
  await nextTick();
}

async function closeByEscape() {
  document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
  await nextTick();
  await nextTick();
}

describe("HintTooltip, mounted and closed", () => {
  it("makes the slotted button the trigger itself, with no element of its own around it", () => {
    wrapper = mountHint();
    const trigger = triggerOf(wrapper);
    expect(trigger.hasAttribute("data-state")).toBe(true);
    expect(trigger.parentElement).toBe(hostOf(wrapper));
    expect(hostOf(wrapper).children).toHaveLength(1);
  });

  it("starts closed: data-state is closed and the text is nowhere in the document", () => {
    wrapper = mountHint();
    expect(triggerOf(wrapper).getAttribute("data-state")).toBe("closed");
    expect(bodyText()).not.toContain(TEXT);
  });
});

describe("HintTooltip, open and close", () => {
  it("opens on focus: the text is in the document, portalled outside the component", async () => {
    wrapper = mountHint();
    await open(wrapper);

    expect(bodyText()).toContain(TEXT);
    expect(hostOf(wrapper).textContent).not.toContain(TEXT);
    expect(triggerOf(wrapper).getAttribute("data-state")).not.toBe("closed");

    const tooltip = document.body.querySelector("[role='tooltip']");
    expect(tooltip?.textContent).toBe(TEXT);
    const content = document.body.querySelector("[data-side]");
    expect(content?.getAttribute("data-side")).toBe("bottom");
  });

  it("closes on Escape: the text is gone and data-state is closed again", async () => {
    wrapper = mountHint();
    await open(wrapper);
    expect(bodyText()).toContain(TEXT);

    await closeByEscape();
    expect(bodyText()).not.toContain(TEXT);
    expect(triggerOf(wrapper).getAttribute("data-state")).toBe("closed");
  });
});

describe("HintTooltip, the text prop", () => {
  it("while open, a new text replaces the shown one", async () => {
    wrapper = mountHint();
    await open(wrapper);
    expect(bodyText()).toContain(TEXT);

    expect(shownText()).toBe(TEXT);

    await wrapper.setProps({ text: NEW_TEXT });
    expect(bodyText()).toContain(NEW_TEXT);
    expect(shownText()).toBe(NEW_TEXT);
    expect(shownText()).not.toContain(TEXT);
  });
});
