(() => {
  const root = document.documentElement;
  const toggle = document.querySelector(".theme-toggle");
  const chrome = document.querySelector('meta[name="theme-color"]');
  if (toggle && chrome) {
    toggle.setAttribute("aria-pressed", String(root.dataset.theme === "dark"));
    toggle.addEventListener("click", () => {
      const theme = root.dataset.theme === "dark" ? "light" : "dark";
      root.dataset.theme = theme;
      chrome.content = chrome.dataset[theme];
      toggle.setAttribute("aria-pressed", String(theme === "dark"));
      try {
        localStorage.setItem("owlspace-theme", theme);
      } catch {
        // The theme still applies without storage.
      }
    });
  }

  const languages = document.querySelector("details.language-control");
  if (!languages) return;
  const summary = languages.querySelector("summary");
  languages.addEventListener("keydown", (event) => {
    if (event.key !== "Escape" || !languages.open) return;
    languages.open = false;
    summary.focus();
  });
  document.addEventListener("pointerdown", (event) => {
    if (!languages.contains(event.target)) languages.open = false;
  });
})();
