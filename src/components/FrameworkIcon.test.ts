import { mount } from "@vue/test-utils";
import { describe, expect, it } from "vitest";
import { brandIcon, isNearBlack } from "../lib/brand-icons";
import FrameworkIcon from "./FrameworkIcon.vue";

type Entry = { framework: string | null; processName: string };

const fallback = '<span data-testid="fallback">pill</span>';

function mountIcon(entry: Entry, options: { size?: number; withSlot?: boolean } = {}) {
  const { size, withSlot = true } = options;
  return mount(FrameworkIcon, {
    props: { entry, ...(size === undefined ? {} : { size }) },
    ...(withSlot ? { slots: { default: fallback } } : {}),
  });
}

describe("FrameworkIcon", () => {
  it("draws the brand's path on a 24 by 24 viewBox, labelled with the brand's name, in the brand's colour", () => {
    const entry = { framework: "Vite", processName: "node" };
    const brand = brandIcon(entry);
    expect(brand).not.toBeNull();
    // This case covers the coloured branch: fail here if simple-icons ever made Vite near-black.
    expect(isNearBlack(brand?.color ?? "")).toBe(false);

    const wrapper = mountIcon(entry);
    const mark = wrapper.get("[data-testid='framework-icon']");
    expect(mark.attributes("data-brand")).toBe(brand?.title);
    const svg = mark.get("svg");
    expect(svg.attributes("role")).toBe("img");
    expect(svg.attributes("aria-label")).toBe(brand?.title);
    expect(svg.attributes("viewBox")).toBe("0 0 24 24");
    const path = svg.get("path");
    expect(path.attributes("d")).toBe(brand?.path);
    expect(path.attributes("fill")).toBe(brand?.color);
    // A known stack replaces the slot: no text pill beside the mark.
    expect(wrapper.find("[data-testid='fallback']").exists()).toBe(false);
    wrapper.unmount();
  });

  it("draws a near-black brand in the text colour, so it survives dark mode", () => {
    for (const framework of ["Next.js", "Express"]) {
      const entry = { framework, processName: "node" };
      expect(isNearBlack(brandIcon(entry)?.color ?? ""), `${framework} is near-black`).toBe(true);
      const wrapper = mountIcon(entry);
      expect(wrapper.get("path").attributes("fill"), framework).toBe("currentColor");
      wrapper.unmount();
    }
  });

  it("is 16 px by default and takes its size from the size prop, width and height together", () => {
    const entry = { framework: "Vite", processName: "node" };
    const small = mountIcon(entry);
    expect(small.get("svg").attributes("width")).toBe("16");
    expect(small.get("svg").attributes("height")).toBe("16");
    small.unmount();

    const large = mountIcon(entry, { size: 24 });
    expect(large.get("svg").attributes("width")).toBe("24");
    expect(large.get("svg").attributes("height")).toBe("24");
    large.unmount();
  });

  it("titles the mark with the framework as the row names it, else with the brand's name", () => {
    // "PostgreSQL 16" matches the brand on its first word, but the tooltip keeps the full name.
    const versioned = mountIcon({ framework: "PostgreSQL 16", processName: "postgres" });
    const postgres = versioned.get("[data-testid='framework-icon']");
    const postgresBrand = brandIcon({ framework: "PostgreSQL", processName: "" });
    expect(postgresBrand).not.toBeNull();
    expect(postgres.attributes("title")).toBe("PostgreSQL 16");
    expect(postgres.attributes("data-brand")).toBe(postgresBrand?.title);
    versioned.unmount();

    // No framework: the process name picks the brand, and the tooltip falls back to the brand's name.
    const bare = { framework: null, processName: "redis-server" };
    const brand = brandIcon(bare);
    expect(brand).not.toBeNull();
    const byProcess = mountIcon(bare);
    const redis = byProcess.get("[data-testid='framework-icon']");
    expect(redis.attributes("title")).toBe(brand?.title);
    expect(redis.attributes("data-brand")).toBe(brand?.title);
    byProcess.unmount();
  });

  it("shows the slot for a stack it has no mark for, and nothing at all without a slot", () => {
    const unknown = { framework: "AirPlay", processName: "ControlCenter" };
    expect(brandIcon(unknown)).toBeNull();

    const withSlot = mountIcon(unknown);
    expect(withSlot.find("[data-testid='framework-icon']").exists()).toBe(false);
    expect(withSlot.find("svg").exists()).toBe(false);
    expect(withSlot.get("[data-testid='fallback']").text()).toBe("pill");
    withSlot.unmount();

    const withoutSlot = mountIcon(unknown, { withSlot: false });
    expect(withoutSlot.find("[data-testid='framework-icon']").exists()).toBe(false);
    expect(withoutSlot.find("svg").exists()).toBe(false);
    expect(withoutSlot.text()).toBe("");
    withoutSlot.unmount();
  });
});
