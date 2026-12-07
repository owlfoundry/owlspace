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

  try {
    const path = location.pathname;
    if (path !== "/" && path !== "/index.html") return;

    const saved = localStorage.getItem("owlspace-locale");
    const target =
      saved && saved in PREFIXES
        ? saved
        : matchLocale(
            navigator.languages && navigator.languages.length > 0
              ? navigator.languages
              : [navigator.language],
          );

    if (target !== "en") {
      location.replace(PREFIXES[target] + location.search + location.hash);
    }
  } catch {
    // Ignore storage or navigation errors in restricted browsing modes.
  }
})();
