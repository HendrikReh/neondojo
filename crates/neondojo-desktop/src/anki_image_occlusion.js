// The Rust cloze filter supplies normalized mask geometry in data attributes.
globalThis.anki ??= {};
anki.imageOcclusion = {setup() {
    const container = document.getElementById("image-occlusion-container");
    const canvas = document.getElementById("image-occlusion-canvas");
    const image = container?.querySelector("img");
    if (!canvas || !image) return;

    const layout = document.createElement("style");
    layout.textContent = `
        :where(#image-occlusion-container) { position:relative; margin:0 auto; max-height:calc(95vh - 40px); }
        :where(#image-occlusion-container img, #image-occlusion-canvas) {
            position:absolute; inset:0; width:100%; height:100%; max-height:none; max-width:none;
        }
        :where(#image-occlusion-canvas) { pointer-events:none; }`;
    document.head.prepend(layout);
    let hideGeometry = false;
    const masks = Array.from(container.ownerDocument.querySelectorAll("div[data-shape][data-ordinal]"));

    function drawText(ctx, shape, height) {
        const size = Number(shape.fontSize) * height || 40;
        const scale = Number(shape.scale) || 1;
        ctx.scale(scale, scale);
        ctx.font = size + "px Arial";
        ctx.textBaseline = "top";
        const lines = (shape.text || "").split("\n");
        const capital = ctx.measureText("M");
        const lineHeight = 1.5 * (capital.actualBoundingBoxAscent + capital.actualBoundingBoxDescent);
        const width = lines.reduce((max, line) => Math.max(max, ctx.measureText(line).width), 0);
        ctx.fillStyle = "white";
        ctx.fillRect(0, 0, width + 5, lines.length * lineHeight + 5);
        ctx.fillStyle = shape.fill || "black";
        lines.forEach((line, index) => ctx.fillText(line, 0, index * lineHeight));
    }

    function drawMask(ctx, mask, kind, css) {
        const d = mask.dataset;
        if (hideGeometry && d.shape !== "text") return;
        const width = canvas.width, height = canvas.height;
        ctx.save();
        ctx.translate(Number(d.left || 0) * width, Number(d.top || 0) * height);
        // Anki stores rotation as ten-thousandths of one complete turn.
        if (d.shape !== "polygon") ctx.rotate(Number(d.angle || 0) * 2 * Math.PI / 10000);
        const colors = {active:"#ff8e8e", inactive:"#ffeba2", highlight:"transparent"};
        const configured = css.getPropertyValue("--" + kind + "-shape-color").trim();
        ctx.fillStyle = kind === "inactive" && d.fill && d.fill !== "#ffeba2" ? d.fill : configured || colors[kind];
        const border = css.getPropertyValue("--" + kind + "-shape-border").trim().split(/\s+/);
        const stroke = border[0] ? parseFloat(border[0]) : 1;
        ctx.strokeStyle = border.slice(1).join(" ") || "#212121";
        ctx.lineWidth = stroke;
        ctx.beginPath();
        if (d.shape === "text") {
            drawText(ctx, d, height);
        } else {
            if (d.shape === "rect") ctx.rect(0, 0, Number(d.width)*width, Number(d.height)*height);
            if (d.shape === "ellipse") {
                const rx = Math.abs(Number(d.rx)*width), ry = Math.abs(Number(d.ry)*height);
                if (Number.isFinite(rx) && Number.isFinite(ry)) ctx.ellipse(rx, ry, rx, ry, 0, 0, 2*Math.PI);
            }
            if (d.shape === "polygon" && d.points) {
                const points = d.points.trim().split(/\s+/).map(pair => pair.split(",").map(Number));
                // Polygon points use the original drawing coordinates. Its
                // stored left/top sets the final bounding-box position.
                let minX = Infinity, minY = Infinity;
                for (const [x, y] of points) {
                    minX = Math.min(minX, x);
                    minY = Math.min(minY, y);
                }
                points.forEach(([x, y], i) => {
                    const px = (x - minX) * width, py = (y - minY) * height;
                    if (i === 0) ctx.moveTo(px, py); else ctx.lineTo(px, py);
                });
                ctx.closePath();
            }
            ctx.fill();
            if (stroke) ctx.stroke();
        }
        ctx.restore();
    }

    function draw() {
        if (!image.naturalWidth || !image.naturalHeight) return;
        container.style.aspectRatio = image.naturalWidth + " / " + image.naturalHeight;
        let width = canvas.clientWidth * devicePixelRatio, height = canvas.clientHeight * devicePixelRatio;
        if (!width || !height) return;
        const scale = Math.min(width/image.naturalWidth, height/image.naturalHeight);
        width = scale * image.naturalWidth;
        height = scale * image.naturalHeight;
        const cap = Math.min(1, 4096 / Math.sqrt(width * height));
        canvas.width = Math.max(1, Math.floor(width * cap));
        canvas.height = Math.max(1, Math.floor(height * cap));
        const ctx = canvas.getContext("2d"), css = getComputedStyle(canvas);
        for (const [kind, name] of [["active","cloze"],["inactive","cloze-inactive"],["highlight","cloze-highlight"]]) {
            for (const mask of masks) {
                if (mask.classList.contains(name) && (kind !== "inactive" || mask.dataset.occludeinactive === "1"))
                    drawMask(ctx, mask, kind, css);
            }
        }
    }

    function ready() {
        const toggle = document.getElementById("toggle");
        if (toggle && masks.some(mask => mask.dataset.occludeinactive === "1")) {
            const flip = () => { hideGeometry = !hideGeometry; draw(); };
            toggle.addEventListener("click", flip);
            window.addEventListener("keydown", event => { if (event.key === "M") flip(); });
        } else if (toggle) {
            toggle.style.display = "none";
        }
        image.addEventListener("load", draw);
        new ResizeObserver(draw).observe(container);
        draw();
    }
    if (document.readyState === "loading") document.addEventListener("DOMContentLoaded", ready, {once:true});
    else ready();
}};
