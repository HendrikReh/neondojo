// Runs inside one sandboxed card document, after its template and media base.
(() => {
    const {question, answer, side, play_label} =
        JSON.parse(document.currentScript.previousElementSibling.textContent);
    let player;

    function stop() {
        if (!player) return;
        player.onended = player.onerror = null;
        player.pause();
        player.removeAttribute("src");
        player.load();
        player.remove();
        player = null;
    }

    function play(queue, index = 0) {
        stop();
        if (index >= queue.length) return;
        const clip = document.createElement("audio");
        player = clip;
        document.body.append(clip);
        const next = () => {
            if (player === clip && clip.isConnected) play(queue, index + 1);
        };
        clip.onended = clip.onerror = next;
        clip.src = "./" + encodeURIComponent(queue[index]);
        clip.play().catch(error => {
            if (player !== clip || !clip.isConnected) return;
            if (error.name === "NotAllowedError") stop(); // The inline replay button remains available.
            else next();
        });
    }

    const nodes = [];
    const walker = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
    while (walker.nextNode()) {
        const node = walker.currentNode;
        if (node.data.includes("[anki:play:") && !node.parentElement.closest("script,style,textarea,title")) {
            nodes.push(node);
        }
    }
    for (const node of nodes) {
        const fragment = document.createDocumentFragment();
        let end = 0;
        for (const match of node.data.matchAll(/\[anki:play:([qa]):(\d+)\]/g)) {
            const file = (match[1] === "q" ? question : answer)[Number(match[2])];
            if (!file) continue;
            const button = document.createElement("button");
            button.type = "button";
            button.textContent = "▶";
            button.title = button.ariaLabel = play_label + " " + file;
            button.addEventListener("click", () => play([file]));
            fragment.append(node.data.slice(end, match.index), button);
            end = match.index + match[0].length;
        }
        if (end) {
            fragment.append(node.data.slice(end));
            node.replaceWith(fragment);
        }
    }
    window.addEventListener("pagehide", stop, {once: true});
    play(side === "front" ? question : answer);
})();
