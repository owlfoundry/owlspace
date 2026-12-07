// Page-level motion for the static landing page. Loaded from the external
// entry so the strict same-origin CSP stays free of inline script.
export function startMotion() {
  document
    .querySelectorAll<HTMLElement>("[data-locale-choice]")
    .forEach((link) => {
      link.addEventListener("click", () => {
        const code = link.dataset.localeChoice;
        if (!code) return;
        try {
          localStorage.setItem("owlspace-locale", code);
        } catch {
          // Ignore storage errors in restricted browsing modes.
        }
      });
    });

  const header = document.querySelector<HTMLElement>("[data-owl-site-header]");
  if (header) {
    const update = () =>
      header.classList.toggle("is-scrolled", window.scrollY > 8);
    update();
    window.addEventListener("scroll", update, { passive: true });
  }

  const targets = document.querySelectorAll<HTMLElement>("[data-reveal]");
  const reduced = window.matchMedia("(prefers-reduced-motion: reduce)").matches;
  if (reduced || !("IntersectionObserver" in window)) {
    targets.forEach((target) => target.classList.add("is-visible"));
    return;
  }
  document.documentElement.classList.add("has-motion");
  const observer = new IntersectionObserver(
    (entries) => {
      for (const entry of entries) {
        if (!entry.isIntersecting) continue;
        entry.target.classList.add("is-visible");
        observer.unobserve(entry.target);
      }
    },
    { rootMargin: "0px 0px -12% 0px", threshold: 0.08 },
  );
  targets.forEach((target) => observer.observe(target));
}
