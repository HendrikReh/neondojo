// XG2Anki's desktop multiple-choice buttons issue this Anki reviewer command.
if (location.pathname.endsWith("/front")) {
    window.pycmd = function (command) {
        if (command === "ans") {
            window.webkit.messageHandlers.xg2ankiReview.postMessage("ans");
        }
    };
}

// The reviewer gives template scripts a fully mounted card, even when their
// script element occurs before the element they access.
{
    const face = document.getElementById("nd-original-face");
    const card = document.getElementById("qa");
    card.innerHTML = JSON.parse(face.textContent);
    face.remove();
    for (const original of card.querySelectorAll("script")) {
        const script = document.createElement("script");
        for (const attr of original.attributes) script.setAttribute(attr.name, attr.value);
        script.textContent = original.textContent;
        original.replaceWith(script);
    }
}
