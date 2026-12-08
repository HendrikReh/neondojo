(() => {
    // Anki keeps a single global object on reveal. Only inspect the controls
    // read by scripts on this side; the front's unused variables can remain there.
    const used = new Set([...document.querySelectorAll("#qa script")]
        .flatMap(script => script.textContent.match(/\boption_[A-Za-z0-9_]+/g) || []));
    const options = Object.fromEntries(Object.keys(window).filter(k => used.has(k))
        .sort().map(k => [k, String(window[k])]));
    const regions = {};
    for (const id of ["possize", "possizeS", "possize2S", "pipcount", "movequestion",
        "setanswerA", "setanswerB", "scorematrix", "scorematrix2", "scorematrixinfo",
        "estimation", "candidatelistarea", "candidatelist", "dicedistributionbutton",
        "comparablepositionsbutton", "bgblitzdata1", "fixedpos1", "pipcount2"]) {
        const node = document.getElementById(id);
        if (!node) continue;
        regions[id] = { display: getComputedStyle(node).display, width: node.style.width,
            text: node.textContent.replace(/\s+/g, " ").trim().slice(0, 256) };
    }
    return JSON.stringify({settings: document.querySelector("#options").value,
        choice: document.body.dataset.choice || "", options, regions});
})()
