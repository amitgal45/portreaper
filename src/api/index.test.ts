import { mount, type VueWrapper } from "@vue/test-utils";
import { afterEach, describe, expect, it, vi } from "vitest";
import { defineComponent, h } from "vue";
import type { PortApi } from "../types";
import { API_KEY, api, isTauri, provideApi, useApi } from "./index";
import { createMockApi, mockApi } from "./mock";

let mounted: VueWrapper | null = null;

afterEach(() => {
  Reflect.deleteProperty(window, "__TAURI_INTERNALS__");
  mounted?.unmount();
  mounted = null;
});

describe("isTauri", () => {
  it("is false in the test DOM", () => {
    expect("__TAURI_INTERNALS__" in window).toBe(false);
    expect(isTauri()).toBe(false);
  });

  it("is true while window.__TAURI_INTERNALS__ exists, and false again once it is gone", () => {
    Reflect.set(window, "__TAURI_INTERNALS__", {});
    try {
      expect(isTauri()).toBe(true);
    } finally {
      Reflect.deleteProperty(window, "__TAURI_INTERNALS__");
    }
    expect("__TAURI_INTERNALS__" in window).toBe(false);
    expect(isTauri()).toBe(false);
  });
});

describe("api", () => {
  it("is the mock outside Tauri", () => {
    expect(api).toBe(mockApi);
  });
});

describe("provideApi", () => {
  /** What `provideApi()` returned in the host, and what `useApi()` gave the child below it. */
  function mountHost(impl: PortApi | undefined, fromAbove?: PortApi) {
    const seen: { provided?: PortApi; used?: PortApi } = {};
    const Child = defineComponent({
      setup() {
        seen.used = useApi();
        return () => h("span");
      },
    });
    const Host = defineComponent({
      setup() {
        seen.provided = provideApi(impl);
        return () => h(Child);
      },
    });
    mounted = mount(Host, fromAbove ? { global: { provide: { [API_KEY as symbol]: fromAbove } } } : {});
    return seen;
  }

  it("an explicit impl wins over an api provided from above", () => {
    const fromAbove = createMockApi();
    const explicit = createMockApi();
    expect(explicit).not.toBe(fromAbove);
    const seen = mountHost(explicit, fromAbove);
    expect(seen.provided).toBe(explicit);
    expect(seen.used).toBe(explicit);
  });

  it("with no impl, an api provided from above wins over the singleton", () => {
    const fromAbove = createMockApi();
    const seen = mountHost(undefined, fromAbove);
    expect(seen.provided).toBe(fromAbove);
    expect(seen.used).toBe(fromAbove);
    expect(seen.used).not.toBe(api);
  });

  it("with no impl and nothing above, it takes the singleton", () => {
    const seen = mountHost(undefined);
    expect(seen.provided).toBe(api);
    expect(seen.used).toBe(api);
  });
});

describe("useApi", () => {
  it("throws with no provideApi() in an ancestor", () => {
    // Vue warns about the unhandled error in setup before it rethrows: keep that out of the output.
    const warn = vi.spyOn(console, "warn").mockImplementation(() => {});
    try {
      const Orphan = defineComponent({
        setup() {
          useApi();
          return () => h("span");
        },
      });
      expect(() => mount(Orphan)).toThrow("useApi() needs provideApi() in an ancestor");
    } finally {
      warn.mockRestore();
    }
  });
});
