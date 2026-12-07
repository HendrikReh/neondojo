// Draw the normalized geometry produced by the Rust image-occlusion filter.
globalThis.anki ??= {};
anki.imageOcclusion = {setup() {
    const container = document.getElementById("image-occlusion-container");
    const canvas = document.getElementById("image-occlusion-canvas");
    const image = container.querySelector("img");
    container.style.cssText += ";position:relative;display:inline-block;max-width:100%";
    image.style.cssText += ";display:block;max-width:100%;height:auto";
    canvas.style.cssText += ";position:absolute;inset:0;width:100%;height:100%;pointer-events:none";
    let showInactive = true;
    function draw() {
        const {width, height} = image.getBoundingClientRect();
        if (!width || !height) return;
        const ratio = window.devicePixelRatio || 1;
        canvas.width = Math.round(width * ratio);
        canvas.height = Math.round(height * ratio);
        const ctx = canvas.getContext("2d");
        ctx.scale(ratio, ratio);
        const css = getComputedStyle(canvas);
        for (const mask of document.querySelectorAll("[data-shape][data-ordinal]")) {
            const d = mask.dataset;
            const inactive = mask.classList.contains("cloze-inactive");
            if (inactive && (!showInactive || mask.getAttribute("data-occludeinactive") !== "1")) continue;
            const kind = inactive ? "inactive" : mask.classList.contains("cloze-highlight") ? "highlight" : "active";
            ctx.save();
            ctx.translate(Number(d.left || 0) * width, Number(d.top || 0) * height);
            ctx.rotate(Number(d.angle || 0) * Math.PI / 180);
            ctx.fillStyle = d.fill || css.getPropertyValue("--" + kind + "-shape-color").trim() || "#ff8e8e";
            const border = css.getPropertyValue("--" + kind + "-shape-border").trim().split(/\s+/);
            ctx.lineWidth = parseFloat(border[0]) || 1;
            ctx.strokeStyle = border.slice(1).join(" ") || "#212121";
            ctx.beginPath();
            switch (d.shape) {
                case "rect": ctx.rect(0, 0, Number(d.width)*width, Number(d.height)*height); break;
                case "ellipse": {
                    const rx = Math.abs(Number(d.rx)*width), ry = Math.abs(Number(d.ry)*height);
                    ctx.ellipse(rx, ry, rx, ry, 0, 0, Math.PI*2); break;
                }
                case "polygon": {
                    const points = (d.points || "").trim().split(/\s+/);
                    points.forEach((point,i) => {
                        const [x,y] = point.split(",").map(Number);
                        if (!i) ctx.moveTo(x * width, y * height);
                        else ctx.lineTo(x * width, y * height);
                    });
                    ctx.closePath(); break;
                }
                case "text":
                    ctx.font = (Number(d.fontSize || 0.05) * height * Number(d.scale || 1)) + "px sans-serif";
                    ctx.textBaseline = "top"; ctx.fillText(d.text || "",0,0); break;
            }
            ctx.fill(); ctx.stroke(); ctx.restore();
        }
    }
    image.addEventListener("load", draw);
    new ResizeObserver(draw).observe(image);
    function ready() {
        document.getElementById("toggle")?.addEventListener("click", () => {showInactive = !showInactive; draw();});
        draw();
    }
    if (document.readyState === "loading") document.addEventListener("DOMContentLoaded", ready, {once:true});
    else ready();
}};
