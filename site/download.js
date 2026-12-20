// Adds the website the visitor came from (its name only, such as news.ycombinator.com) to the
// download links, which count clicks. The footer says what is counted.
(() => {
  let from = "";
  try {
    from = new URL(document.referrer).hostname;
  } catch {}
  if (!from || from === location.hostname) return;
  for (const link of document.querySelectorAll('a[href^="https://alexcmeyer.com/api/download/"]')) {
    link.href += `?from=${encodeURIComponent(from)}`;
  }
})();

// Names the visitor's system on the hero's download button, and marks that system's card.
// Reads only what the browser reports about itself; the page works without this.
(() => {
  const ua = navigator.userAgent;
  const platform = (navigator.userAgentData && navigator.userAgentData.platform) || navigator.platform || "";
  // Phones and tablets can't run Almanac; leave the page as it is.
  if (/iPhone|iPad|iPod|Android/i.test(ua) || (/Mac/.test(platform) && navigator.maxTouchPoints > 1)) return;
  const os = /Mac/i.test(platform) ? "mac" : /Win/i.test(platform) ? "windows" : /Linux|X11/i.test(platform) ? "linux" : null;
  if (!os) return;
  const card = document.querySelector(`.download[data-os="${os}"]`);
  if (!card) return;
  card.classList.add("is-yours");
  card.parentElement.classList.add("has-yours");
  // The hero's button still goes to the cards, which say what each download needs (Macs have
  // separate apps for Apple Silicon and Intel, and a browser doesn't reliably say which it's on).
  const hero = document.querySelector("[data-download-hero] span");
  if (hero) hero.textContent = `Download for ${{ mac: "Mac", windows: "Windows", linux: "Linux" }[os]}`;
})();
