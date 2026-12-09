// Keep the standalone book linked to the matching chapter on monochange.dev.
(() => {
	const toolbar = document.querySelector(".left-buttons");
	if (!toolbar) return;

	const rawPath = window.location.pathname
		.replace(/^\/monochange\//, "/")
		.replace(/^\//, "")
		.replace(/\.html$/, "");
	const targetHref =
		!rawPath || rawPath === "index" || rawPath === "readme"
			? "https://monochange.dev/book"
			: `https://monochange.dev/book/${rawPath}`;

	const home = document.createElement("a");
	home.href = targetHref;
	home.className = "monochange-site-link";
	home.textContent = "monochange.dev";
	home.setAttribute("aria-label", "Read this chapter on monochange.dev");
	toolbar.append(home);
})();
