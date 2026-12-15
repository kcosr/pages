const el = document.body,
  $ = (s) => document.querySelector(s),
  all = (s) => Array.from(document.querySelectorAll(s));
const reader = document.scrollingElement,
  story = $(".sky-story"),
  index = $(".sky-tabs"),
  chapters = all("[data-chapter]"),
  knob = $(".sky-compare input");
const s = { divider: 48, galaxy: 0, zoom: 0, lens: 0 },
  coord = (n) => n.getBoundingClientRect().top + reader.scrollTop;
function updateProgress() {
  if (story.hidden) return;
  const max = Math.max(1, reader.scrollHeight - reader.clientHeight);
  const pct = Math.min(100, Math.max(0, (reader.scrollTop / max) * 100));
  $(".sky-progress").style.width = pct + "%";
  $(".sky-percent").textContent = Math.round(pct) + "%";
  const h = reader.scrollTop + index.offsetHeight + 27;
  const chapter = Math.max(
    0,
    chapters.findLastIndex((n) => !n.hidden && (coord(n) <= h || pct > 99.6)),
  );
  all("[data-jump]").forEach((b, i) =>
    i === chapter
      ? b.setAttribute("aria-current", "location")
      : b.removeAttribute("aria-current"),
  );
  $(".sky-tabs select").value = chapter;
}
function jumpTo(n) {
  const y = n < 0 ? 0 : coord(chapters[n]) - index.offsetHeight;
  reader.scrollTo({
    top: y,
    behavior: matchMedia("(prefers-reduced-motion: reduce)").matches
      ? "instant"
      : "smooth",
  });
}
function updateSplit() {
  $(".sky-compare").style.setProperty("--split", s.divider + "%");
  knob.setAttribute(
    "aria-valuetext",
    s.divider + "% Hubble, " + (100 - s.divider) + "% Webb",
  );
  $(".sky-compare .sky-left").hidden = s.divider < 10;
  $(".sky-compare .sky-right").hidden = s.divider > 90;
}
function updateSky() {
  knob.value = s.divider;
  updateSplit();
  all("[data-lens]").forEach((b, i) =>
    b.setAttribute("aria-pressed", i === s.lens),
  );
  all(".sky-ring img").forEach((img, i) => (img.hidden = i !== s.lens));
  $(".sky-ring .sky-label").textContent = s.lens === 0 ? "NIRCam" : "MIRI";
  $(".sky-camera").innerHTML = [
    "<b>Near-infrared.</b> A bright star dominates the center. The fainter star beside it shed the material that formed these rippling shells.",
    "<b>Mid-infrared.</b> Two stars stand out. The small reddish point to the left is the dust-covered star that shed those outer layers.",
  ][s.lens];
  all("[data-gal]").forEach((b, i) =>
    b.setAttribute("aria-pressed", i === s.galaxy),
  );
  $(".sky-answer").innerHTML = [
    "<b>A · The central pair.</b> Two bright cores share a hazy envelope. Both galaxies belong to the distant group, roughly 290 million light-years away.",
    "<b>B · The foreground galaxy.</b> You found it. NGC 7320 is about 40 million light-years away. The other four are more than seven times farther from us.",
    "<b>C · The upper spiral.</b> NGC 7319 belongs to the distant group. Follow the faint arm that sweeps out from its bright core toward the upper left.",
    "<b>D · The lower galaxy.</b> The gap around NGC 7317 makes it look isolated, but it sits at about the same distance as the central pair.",
  ][s.galaxy];
  all("[data-zoom]").forEach((b, i) =>
    b.setAttribute("aria-pressed", i === s.zoom),
  );
  const cliffs = $(".sky-cliffs img");
  cliffs.style.transformOrigin = ["50% 50%", "18% 31%", "45% 38%", "87% 22%"][
    s.zoom
  ];
  cliffs.style.transform = s.zoom ? "scale(2.7)" : "scale(1)";
  $(".sky-detail").innerHTML = [
    "<b>Wide view.</b> The massive stars carving out this space sit above the top edge of the photograph.",
    "<b>The pillar.</b> Look for a thin finger of dark material on the left, silhouetted against the bright blue cavity.",
    "<b>The ridge.</b> Follow the thin bright edge where the blue region meets the dense orange cloud.",
    "<b>The star.</b> The sharp rays around bright stars come from the telescope’s optics. Compare their shape with the rays in the deep field.",
  ][s.zoom];
}
knob.addEventListener("input", () => {
  s.divider = knob.valueAsNumber;
  updateSplit();
});

$(".sky-tabs select").addEventListener("change", (e) =>
  jumpTo(Number(e.target.value)),
);
story.addEventListener("click", (event) => {
  const b = event.target.closest("button");
  if (!b) return;
  const d = b.dataset;
  if (d.top !== undefined) {
    jumpTo(-1);
    return;
  }
  if (d.jump !== undefined) {
    jumpTo(Number(d.jump));
    return;
  }
  if (d.lens !== undefined) s.lens = Number(d.lens);
  if (d.gal !== undefined) s.galaxy = Number(d.gal);
  if (d.zoom !== undefined) s.zoom = Number(d.zoom);
  updateSky();
  updateProgress();
});

addEventListener("scroll", updateProgress, { passive: true });
updateSky();
updateProgress();
