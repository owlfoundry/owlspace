(() => {
  const box = document.querySelector("[data-agent-prompt]");
  if (!box) return;
  const prompt = box
    .querySelector("[data-agent-prompt-text]")
    .textContent.trim();
  const button = box.querySelector("[data-agent-copy]");
  const status = box.querySelector("[data-agent-copy-status]");

  button.hidden = false;
  button.addEventListener("click", async () => {
    status.textContent = "";
    try {
      await navigator.clipboard.writeText(prompt);
      status.textContent = status.dataset.copied;
    } catch {
      status.textContent = status.dataset.copyFailed;
    }
  });
})();
