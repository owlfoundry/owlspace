(() => {
  let preference;
  try {
    preference =
      localStorage.getItem("owlspace.theme") ??
      localStorage.getItem("owlspace-theme");
  } catch {
    // System preference still works when storage is disabled.
  }
  const theme =
    preference === "light" || preference === "dark"
      ? preference
      : matchMedia("(prefers-color-scheme: dark)").matches
        ? "dark"
        : "light";
  document.documentElement.dataset.theme = theme;
  const colors = {
    light: { shell: "#f4eee4", surface: "#fffdf9" },
    dark: { shell: "#191716", surface: "#231f1d" },
  };
  const surface = matchMedia("(min-width: 960px)").matches
    ? "shell"
    : "surface";
  document.querySelector('meta[name="theme-color"]').content =
    colors[theme][surface];
})();
