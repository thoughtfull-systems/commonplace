const button = document.querySelector<HTMLButtonElement>("#access")!;
const feedback = document.querySelector<HTMLElement>("#status")!;
const downloads = { origins: ["http://*/*", "https://*/*"] };

async function refresh() {
  const enabled = await browser.permissions.contains(downloads);
  button.dataset.enabled = String(enabled);
  button.textContent = enabled ? "Remove download access" : "Allow image downloads";
  feedback.textContent = enabled ? "Cross-site downloads enabled." : "Cross-site downloads optional.";
  button.disabled = false;
}

button.addEventListener("click", async () => {
  try {
    if (button.dataset.enabled === "true") await browser.permissions.remove(downloads);
    else await browser.permissions.request(downloads);
    await refresh();
  } catch (error) {
    feedback.textContent = String(error);
  }
});
void refresh();
