(() => {
  let theme = "light";
  try {
    if (localStorage.getItem("owlspace-theme") === "dark") theme = "dark";
  } catch {
    // Light is also the default when storage is unavailable.
  }
  document.documentElement.dataset.theme = theme;
  const chrome = document.querySelector('meta[name="theme-color"]');
  chrome.content = chrome.dataset[theme];
})();
