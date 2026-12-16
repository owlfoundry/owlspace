// Page-level motion for the static landing page. Loaded from the external
// entry so the strict same-origin CSP stays free of inline script.
export function startMotion() {
  const header = document.querySelector<HTMLElement>("[data-owl-site-header]");
  if (header) {
    const update = () =>
      header.classList.toggle("is-scrolled", window.scrollY > 8);
    update();
    window.addEventListener("scroll", update, { passive: true });
  }

  if (!("IntersectionObserver" in window)) return;
  const targets = document.querySelectorAll<HTMLElement>("[data-reveal]");
  const observer = new IntersectionObserver(
    (entries) => {
      for (const entry of entries) {
        if (!entry.isIntersecting) continue;
        entry.target.classList.add("is-visible");
        observer.unobserve(entry.target);
      }
    },
    { rootMargin: "0px 0px -6% 0px", threshold: 0 },
  );
  // Visible content and direct deep links must not flash out on hydration.
  targets.forEach((target) => {
    const box = target.getBoundingClientRect();
    if (box.top < window.innerHeight && box.bottom > 0) {
      target.classList.add("is-visible");
    } else {
      observer.observe(target);
    }
  });
  document.documentElement.classList.add("has-motion");
}
