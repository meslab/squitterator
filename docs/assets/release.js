// Resolve the latest published release from the GitHub API at load time.
// Everything degrades gracefully: without JavaScript (or when the API is
// rate-limited) the links fall back to the /releases/latest redirect.
(function () {
  "use strict";

  var REPO = "meslab/squitterator";
  var API = "https://api.github.com/repos/" + REPO + "/releases/latest";
  var RELEASES = "https://github.com/" + REPO + "/releases";

  function all(selector) {
    return Array.prototype.slice.call(document.querySelectorAll(selector));
  }

  function setText(selector, text) {
    all(selector).forEach(function (el) {
      el.textContent = text;
    });
  }

  function setHref(selector, href) {
    all(selector).forEach(function (el) {
      el.href = href;
    });
  }

  function formatDate(iso) {
    if (!iso) return "";
    var date = new Date(iso);
    if (isNaN(date.getTime())) return "";
    return date.toLocaleDateString(undefined, {
      year: "numeric",
      month: "short",
      day: "numeric",
    });
  }

  function resolveLatestRelease() {
    fetch(API, { headers: { Accept: "application/vnd.github+json" } })
      .then(function (response) {
        if (!response.ok) throw new Error("HTTP " + response.status);
        return response.json();
      })
      .then(function (release) {
        var tag = release.tag_name || "latest";
        setText("[data-release-version]", tag);
        setText(
          "[data-release-date]",
          release.published_at ? "Published " + formatDate(release.published_at) : ""
        );
        setHref("[data-release-notes]", release.html_url || RELEASES + "/latest");
        setHref("[data-release-zip]", release.zipball_url || RELEASES + "/latest");
        setHref("[data-release-tar]", release.tarball_url || RELEASES + "/latest");
        setText("[data-release-status]", "Resolved live from the GitHub API.");
        document.documentElement.setAttribute("data-latest-release", tag);
      })
      .catch(function () {
        setText("[data-release-version]", "latest release");
        setText("[data-release-date]", "");
        setText(
          "[data-release-status]",
          "Live lookup unavailable — links open the releases page instead."
        );
      });
  }

  function wireCopyButtons() {
    all("[data-copy]").forEach(function (button) {
      button.addEventListener("click", function () {
        var text = button.getAttribute("data-copy") || "";
        if (!navigator.clipboard || !navigator.clipboard.writeText) return;
        navigator.clipboard.writeText(text).then(
          function () {
            var original = button.textContent;
            button.textContent = "Copied";
            button.classList.add("is-copied");
            setTimeout(function () {
              button.textContent = original;
              button.classList.remove("is-copied");
            }, 1600);
          },
          function () {}
        );
      });
    });
  }

  resolveLatestRelease();
  wireCopyButtons();
})();
