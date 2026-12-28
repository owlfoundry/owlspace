import { copyFile } from "node:fs/promises";
import { join } from "node:path";
import { defineConfig } from "vitepress";

const base = "/docs/";
const hostname = "https://owlspace.app";

function navigation(zh = false) {
  const guide = zh ? "/zh/guide/" : "/guide/";
  const site = zh ? `${hostname}/zh` : hostname;
  const home = zh ? "OwlSpace 首页" : "OwlSpace Home";
  return {
    nav: [
      { text: zh ? "指南" : "Guide", link: `${guide}getting-started` },
      { text: zh ? "对比" : "Compare", link: `${site}/compare/` },
      { text: zh ? "工具" : "Tools", link: `${hostname}/tools/` },
      { text: zh ? "定价" : "Pricing", link: `${site}/pricing/` },
      { text: zh ? "打开应用" : "Open App", link: `${hostname}/app/` },
    ],
    footer: {
      message: `<a href="${site}/" target="_blank" rel="noreferrer">${home}</a>`,
    },
    notFound: {
      title: zh ? "页面未找到" : "Page not found",
      quote: zh ? "请检查网址，或返回文档首页查找指南。" : "Check the address or find a guide on the documentation home page.",
      linkText: zh ? "返回文档首页" : "Back to OwlSpace Docs",
      linkLabel: zh ? "返回文档首页" : "Back to OwlSpace Docs",
    },
    sidebar: [
      {
        text: zh ? "开始协作" : "Start here",
        items: [
          { text: zh ? "快速入门" : "Getting started", link: `${guide}getting-started` },
          { text: zh ? "核心概念" : "Core concepts", link: `${guide}core-concepts` },
        ],
      },
      {
        text: zh ? "连接 Agent" : "Connect agents",
        items: [
          { text: zh ? "CLI 与守护进程" : "CLI and daemon", link: `${guide}cli` },
          { text: zh ? "运行时" : "Runtimes", link: `${guide}runtimes` },
          { text: "Remote MCP", link: `${guide}remote-mcp` },
        ],
      },
      {
        text: zh ? "部署与运维" : "Operate OwlSpace",
        items: [
          { text: zh ? "自托管" : "Self-hosting", link: `${guide}self-hosting` },
          { text: zh ? "系统架构" : "Architecture", link: `${guide}architecture` },
          { text: zh ? "安全与许可" : "Security and licensing", link: `${guide}security` },
        ],
      },
      {
        text: zh ? "相关资源" : "Resources",
        items: [
          { text: home, link: `${site}/` },
          { text: zh ? "Remote MCP 概览" : "Remote MCP overview", link: `${site}/remote-mcp/` },
          { text: zh ? "工作区对比" : "Workspace comparison", link: `${site}/compare/` },
          { text: zh ? "免费浏览器工具" : "Free browser tools", link: `${hostname}/tools/` },
        ],
      },
    ],
  };
}

export default defineConfig({
  title: "OwlSpace Docs",
  description: "Coordinate work across people, AI agents and machines with OwlSpace.",
  base,
  cleanUrls: true,
  outDir: ".vitepress/dist/docs",
  // Mermaid is loaded only on diagram pages. Its largest lazy chunk is 691 kB.
  vite: { build: { chunkSizeWarningLimit: 700 } },
  sitemap: {
    hostname,
    // VitePress 1 generates root-relative page names, including alternate locales.
    transformItems: (items) => items.map((item) => ({
      ...item,
      url: base + item.url,
      links: item.links?.map((link) => ({ ...link, url: base + link.url })),
    })),
  },
  transformHead({ page, siteData, title, description }) {
    if (page === "404.md") return;

    const path = page.replace(/^zh\//, "").replace(/(^|\/)index\.md$/, "$1").replace(/\.md$/, "");
    const en = `${hostname}${base}${path}`;
    const zh = `${hostname}${base}zh/${path}`;
    const canonical = siteData.lang === "zh-CN" ? zh : en;
    return [
      ["link", { rel: "canonical", href: canonical }],
      ["link", { rel: "alternate", hreflang: "en-US", href: en }],
      ["link", { rel: "alternate", hreflang: "zh-CN", href: zh }],
      ["link", { rel: "alternate", hreflang: "x-default", href: en }],
      ["meta", { property: "og:type", content: path ? "article" : "website" }],
      ["meta", { property: "og:site_name", content: "OwlSpace" }],
      ["meta", { property: "og:title", content: title }],
      ["meta", { property: "og:description", content: description }],
      ["meta", { property: "og:url", content: canonical }],
      ["meta", { property: "og:image", content: `${hostname}/og-image.png` }],
      ["meta", { name: "twitter:card", content: "summary_large_image" }],
    ];
  },
  async buildEnd({ outDir, root }) {
    // Wrangler reads these at the asset root, one level above the mounted site.
    await copyFile(join(outDir, "404.html"), join(outDir, "../404.html"));
    await copyFile(join(root, "_headers"), join(outDir, "../_headers"));
  },
  head: [["link", { rel: "icon", type: "image/svg+xml", href: `${base}favicon.svg` }]],
  markdown: {
    config(md) {
      const fence = md.renderer.rules.fence!;
      md.renderer.rules.fence = (tokens, index, options, env, renderer) => {
        const token = tokens[index];
        if (token.info.trim() === "mermaid") {
          return `<MermaidDiagram encoded="${encodeURIComponent(token.content)}" />`;
        }
        return fence(tokens, index, options, env, renderer);
      };
    },
  },
  locales: {
    root: { label: "English", lang: "en-US" },
    zh: {
      label: "简体中文",
      lang: "zh-CN",
      title: "OwlSpace 文档",
      description: "用 OwlSpace 组织团队协作，让不同机器上的 AI Agent 参与同一项工作。",
      themeConfig: {
        ...navigation(true),
        outline: { label: "本页目录" },
        docFooter: { prev: "上一页", next: "下一页" },
        returnToTopLabel: "返回顶部",
        sidebarMenuLabel: "菜单",
        darkModeSwitchLabel: "外观",
        lightModeSwitchTitle: "切换到浅色模式",
        darkModeSwitchTitle: "切换到深色模式",
        langMenuLabel: "切换语言",
        skipToContentLabel: "跳转到正文",
      },
    },
  },
  themeConfig: {
    ...navigation(),
    logo: "/favicon.svg",
    socialLinks: [{ icon: "github", link: "https://github.com/owlfoundry/owlspace" }],
    search: {
      provider: "local",
      options: {
        miniSearch: {
          options: {
            tokenize: (text) => Array.from(new Intl.Segmenter("zh", { granularity: "word" }).segment(text))
              .filter((part) => part.isWordLike)
              .map((part) => part.segment),
          },
        },
        locales: {
          zh: {
            translations: {
              button: { buttonText: "搜索文档", buttonAriaLabel: "搜索文档" },
              modal: {
                displayDetails: "显示详情",
                resetButtonTitle: "清空搜索",
                backButtonTitle: "关闭搜索",
                noResultsText: "没有找到结果",
                footer: {
                  selectText: "打开",
                  selectKeyAriaLabel: "回车键",
                  navigateText: "切换结果",
                  navigateUpKeyAriaLabel: "向上箭头键",
                  navigateDownKeyAriaLabel: "向下箭头键",
                  closeText: "关闭",
                  closeKeyAriaLabel: "Esc 键",
                },
              },
            },
          },
        },
      },
    },
  },
});
