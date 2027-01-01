(() => {
  for (const box of document.querySelectorAll("[data-agent-prompt]")) {
    const textEl = box.querySelector("[data-agent-prompt-text]");
    const prompt =
      box.dataset.agentPromptValue || (textEl ? textEl.textContent.trim() : "");
    const button = box.querySelector("[data-agent-copy]");
    const status = box.querySelector("[data-agent-copy-status]");
    if (!button || !status || !prompt) continue;

    const labelEl = button.querySelector("[data-agent-copy-label]");
    let resetTimer = 0;

    button.hidden = false;
    button.addEventListener("click", async () => {
      if (resetTimer && typeof window !== "undefined" && window.clearTimeout) {
        window.clearTimeout(resetTimer);
        resetTimer = 0;
      }
      status.textContent = "";
      delete status.dataset.state;
      try {
        await navigator.clipboard.writeText(prompt);
        status.dataset.state = "copied";
        status.textContent = status.dataset.copied || "";
        button.dataset.copied = "true";
        if (labelEl && button.dataset.copiedLabel) {
          labelEl.textContent = button.dataset.copiedLabel;
        }
        if (typeof window !== "undefined" && window.setTimeout) {
          resetTimer = window.setTimeout(() => {
            delete button.dataset.copied;
            if (labelEl && button.dataset.copyLabel) {
              labelEl.textContent = button.dataset.copyLabel;
            }
            resetTimer = 0;
          }, 2000);
        }
      } catch {
        delete button.dataset.copied;
        if (labelEl && button.dataset.copyLabel) {
          labelEl.textContent = button.dataset.copyLabel;
        }
        status.dataset.state = "failed";
        status.textContent = status.dataset.copyFailed || "";
      }
    });
  }
})();
