addToLibrary({
  ove_screen_pixels(axis) {
    const viewport = globalThis.gizletViewport;
    if (viewport) return axis === 0 ? viewport.pixelWidth : viewport.pixelHeight;
    const canvas = document.querySelector("#canvas");
    const size = axis === 0 ? canvas.clientWidth : canvas.clientHeight;
    return Math.max(1, Math.round(size * (globalThis.devicePixelRatio || 1)));
  },
  ove_restore_save__deps: ["$FS"],
  ove_restore_save() {
    try {
      const progress = localStorage.getItem("io.gizlet.overeaten.progress.v1");
      if (progress !== null) {
        FS.mkdirTree("/save");
        FS.writeFile("/save/progress.txt", progress);
      }
    } catch (error) { console.warn("Could not restore Overeaten progress", error.message); }
  },
  ove_flush_save__deps: ["$FS"],
  ove_flush_save() {
    try {
      localStorage.setItem("io.gizlet.overeaten.progress.v1", FS.readFile("/save/progress.txt", { encoding: "utf8" }));
      return 1;
    } catch { return 0; }
  }
});
