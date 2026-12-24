import { fileURLToPath, URL } from "node:url";
import { createServer } from "vite";

export async function lifecycleHarness(t, extra = {}, { dom, plugins } = {}) {
  // Render a null React probe: only the root's event setup needs a host container.
  const noop = () => {};
  const document = {
    nodeType: 9,
    baseURI: "https://owlspace.test/",
    activeElement: null,
    addEventListener: noop,
    removeEventListener: noop,
  };
  const window = {
    document,
    HTMLIFrameElement: class {},
    addEventListener: noop,
    removeEventListener: noop,
  };
  document.defaultView = window;
  for (const [name, value] of Object.entries({
    document: dom?.document ?? document,
    window: dom?.window ?? window,
    location: { origin: "https://owlspace.test" },
    BroadcastChannel: undefined,
    IS_REACT_ACT_ENVIRONMENT: true,
    ...extra,
  })) {
    const original = Object.getOwnPropertyDescriptor(globalThis, name);
    Object.defineProperty(globalThis, name, { configurable: true, value });
    t.after(() =>
      original
        ? Object.defineProperty(globalThis, name, original)
        : delete globalThis[name],
    );
  }
  const vite = await createServer({
    root: fileURLToPath(new URL("../", import.meta.url)),
    configFile: false,
    plugins,
    server: { middlewareMode: true, ws: false },
  });
  t.after(() => vite.close());
  const { createRoot } = await import("react-dom/client");
  const root = createRoot(
    dom?.container ?? {
      nodeType: 1,
      nodeName: "DIV",
      tagName: "DIV",
      ownerDocument: document,
      addEventListener: noop,
      removeEventListener: noop,
    },
  );
  return { vite, root };
}
