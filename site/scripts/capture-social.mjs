import { execFileSync } from "node:child_process";
import process from "node:process";
import { fileURLToPath, URL } from "node:url";

const origin = new URL(process.argv[2] ?? "http://127.0.0.1:48787");
if (origin.protocol !== "http:" || origin.hostname !== "127.0.0.1") {
  throw new Error("Serve the built site over HTTP on 127.0.0.1 first.");
}
const session = `owlspace-social-${process.pid}`;
const browser = (...args) =>
  execFileSync("agent-browser", ["--session", session, ...args], {
    stdio: "inherit",
    env: { ...process.env, AGENT_BROWSER_SCREENSHOT_FORMAT: "png" },
  });

// Use the live, second-beat Board with its actual color tokens and locale.
const compose = (title) => `(() => {
  document.documentElement.dataset.theme = "light";
  const board = document.querySelector(".hero-board");
  const heading = document.createElement("h1");
  heading.className = "display-title";
  heading.textContent = ${JSON.stringify(title)};
  const brand = document.querySelector(".site-brand").cloneNode(true);
  const card = document.createElement("main");
  card.className = "social-card";
  card.append(brand, heading, board);
  document.body.replaceChildren(card);
  const style = document.createElement("style");
  style.textContent = \`
    body { margin: 0; overflow: hidden; }
    .social-card {
      height: 630px;
      overflow: hidden;
      padding: 26px 36px 0;
      text-align: center;
      background: radial-gradient(ellipse at 50% 26%, var(--owl-surface), var(--site-canvas));
    }
    .social-card .site-brand { height: 32px; font-size: 22px; }
    .social-card h1 { margin: 11px 0 20px; font-size: 46px; }
    .social-card .hero-board { width: 100%; max-width: none; text-align: start; }
    .social-card .workspace-content { block-size: 360px; }
    .social-card .workspace-detail { padding: 12px 14px; scrollbar-width: none; }
    .social-card .detail-fields, .social-card .runtime-dock { display: none; }
  \`;
  document.head.append(style);
  return document.fonts.ready.then(() => true);
})()`;

try {
  browser("set", "viewport", "1200", "630");
  browser("set", "media", "light", "reduced-motion");
  for (const [route, file, title] of [
    ["/", "og-image.png", "One board for people and agents."],
    ["/zh/", "og-image-zh.png", "人和 Agent，共用一张看板。"],
  ]) {
    browser("open", new URL(route, origin).href);
    browser(
      "wait",
      "--fn",
      'document.querySelectorAll(".scenario-steps button").length === 3',
    );
    browser("click", ".scenario-steps button:nth-of-type(2)");
    browser(
      "wait",
      "--fn",
      'document.querySelector(".scenario-bar")?.dataset.beat === "2"',
    );
    browser("eval", compose(title));
    browser(
      "screenshot",
      fileURLToPath(new URL(`../public/${file}`, import.meta.url)),
    );
  }
} finally {
  browser("close");
}
