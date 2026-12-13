(() => {
  let preference;
  try {
    preference = localStorage.getItem("owlspace.theme");
  } catch {
    // System preference still works when storage is disabled.
  }
  document.documentElement.dataset.theme =
    preference === "light" || preference === "dark"
      ? preference
      : matchMedia("(prefers-color-scheme: dark)").matches
        ? "dark"
        : "light";
})();
