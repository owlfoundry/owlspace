export function createTestDom() {
  const noop = () => {};
  class Node {
    constructor(nodeType, nodeName) {
      this.nodeType = nodeType;
      this.nodeName = nodeName;
      this.tagName = nodeName;
      this.childNodes = [];
      this.parentNode = null;
      this.ownerDocument = document;
      this.attributes = new Map();
      this.dataset = {};
      this.style = {};
      this.disabled = false;
      this.value = "";
      this.open = false;
      this.isConnected = false;
    }
    get firstChild() {
      return this.childNodes[0] ?? null;
    }
    get textContent() {
      return this.nodeType === 3
        ? (this.nodeValue ?? "")
        : this.childNodes.map((child) => child.textContent).join("");
    }
    set textContent(value) {
      this.childNodes = [];
      if (value) this.appendChild(document.createTextNode(String(value)));
    }
    appendChild(child) {
      if (child.parentNode) child.parentNode.removeChild(child);
      child.parentNode = this;
      this.childNodes.push(child);
      return child;
    }
    insertBefore(child, before) {
      if (!before) return this.appendChild(child);
      if (child.parentNode) child.parentNode.removeChild(child);
      const idx = this.childNodes.indexOf(before);
      child.parentNode = this;
      if (idx === -1) this.childNodes.push(child);
      else this.childNodes.splice(idx, 0, child);
      return child;
    }
    removeChild(child) {
      const idx = this.childNodes.indexOf(child);
      if (idx >= 0) this.childNodes.splice(idx, 1);
      child.parentNode = null;
      return child;
    }
    setAttribute(name, value) {
      const str = String(value);
      this.attributes.set(name, str);
      if (name === "disabled") this.disabled = true;
      if (name === "open") this.open = true;
      if (name.startsWith("data-")) {
        const key = name
          .slice(5)
          .replace(/-([a-z])/g, (_, ch) => ch.toUpperCase());
        this.dataset[key] = str;
      }
    }
    removeAttribute(name) {
      this.attributes.delete(name);
      if (name === "disabled") this.disabled = false;
      if (name === "open") this.open = false;
    }
    getAttribute(name) {
      return this.attributes.get(name) ?? null;
    }
    hasAttribute(name) {
      return this.attributes.has(name);
    }
    addEventListener() {}
    removeEventListener() {}
    contains(other) {
      let cursor = other;
      while (cursor) {
        if (cursor === this) return true;
        cursor = cursor.parentNode;
      }
      return false;
    }
    focus() {}
    showModal() {
      this.open = true;
    }
    close() {
      this.open = false;
    }
    closest() {
      return null;
    }
    matches() {
      return false;
    }
  }
  const document = {
    nodeType: 9,
    baseURI: "https://owlspace.test/",
    activeElement: null,
    documentElement: null,
    addEventListener: noop,
    removeEventListener: noop,
    createElement(tag) {
      return new Node(1, tag.toUpperCase());
    },
    createElementNS(_ns, tag) {
      return new Node(1, tag.toUpperCase());
    },
    createTextNode(text) {
      const node = new Node(3, "#text");
      node.nodeValue = String(text);
      return node;
    },
    createComment(text) {
      const node = new Node(8, "#comment");
      node.nodeValue = String(text);
      return node;
    },
    getElementById: () => null,
  };
  document.documentElement = new Node(1, "HTML");
  const window = {
    document,
    HTMLIFrameElement: class {},
    HTMLElement: Node,
    addEventListener: noop,
    removeEventListener: noop,
  };
  document.defaultView = window;
  const container = new Node(1, "DIV");

  function findAll(root, predicate, acc = []) {
    if (predicate(root)) acc.push(root);
    for (const child of root.childNodes) findAll(child, predicate, acc);
    return acc;
  }
  function reactProps(node) {
    const key = Object.keys(node).find((name) =>
      name.startsWith("__reactProps$"),
    );
    return key ? node[key] : undefined;
  }
  return {
    document,
    window,
    container,
    HTMLElement: Node,
    findAll,
    reactProps,
  };
}
