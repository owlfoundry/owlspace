(() => {
  const PREFIXES = {
    en: "/",
    zh: "/zh/",
    "zh-tw": "/zh-tw/",
    ja: "/ja/",
    ko: "/ko/",
    es: "/es/",
    "pt-br": "/pt-br/",
    fr: "/fr/",
    de: "/de/",
    ar: "/ar/",
  };

  function matchLocale(tags) {
    for (const raw of tags) {
      if (!raw) continue;
      const tag = String(raw).toLowerCase().replace(/_/g, "-");
      if (
        tag === "zh-tw" ||
        tag === "zh-hk" ||
        tag === "zh-mo" ||
        tag === "zh-hant" ||
        tag.startsWith("zh-hant-")
      ) {
        return "zh-tw";
      }
      if (tag === "zh" || tag.startsWith("zh-")) return "zh";
      if (tag === "pt" || tag.startsWith("pt-")) return "pt-br";
      const base = tag.split("-")[0];
      if (base in PREFIXES) return base;
    }
    return "en";
  }

  if (location.pathname !== "/" && location.pathname !== "/index.html") return;
  const target = matchLocale(
    navigator.languages?.length ? navigator.languages : [navigator.language],
  );
  if (target === "en") return;

  const suggestion = document.querySelector("[data-language-suggestion]");
  const language = document.querySelector(
    `#header-languages a[data-locale="${target}"]`,
  );
  if (!suggestion || !language) return;

  const link = suggestion.querySelector("a");
  for (const name of ["hreflang", "lang", "dir"]) {
    link.setAttribute(name, language.getAttribute(name));
  }
  link.textContent = language.textContent;
  link.href = language.getAttribute("href") + location.search + location.hash;
  link.addEventListener("click", () => {
    link.href = language.getAttribute("href") + location.search + location.hash;
  });
  suggestion.hidden = false;
})();
