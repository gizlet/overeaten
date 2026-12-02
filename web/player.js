const canvas = document.querySelector("canvas");
const statusText = document.querySelector("#status");
var Module = {
  canvas,
  onAbort(reason) {
    statusText.hidden = false;
    statusText.textContent = `Game could not start: ${reason}`;
  },
};
globalThis.oveScreen = function (screen) {
  if (!canvas.dataset.screen) canvas.focus();
  canvas.dataset.screen = screen;
  statusText.hidden = true;
};
