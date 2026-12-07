import { useEffect, useLayoutEffect, useRef, useState } from "react";

interface TooltipState {
  anchorEl: HTMLElement;
  text: string;
  anchorRect: DOMRect;
  pos: "top" | "bottom";
  align: "center" | "right" | "left";
}

function readTooltipFromTarget(node: EventTarget | null): TooltipState | null {
  if (!(node instanceof Element)) return null;
  const el = node.closest<HTMLElement>("[data-tooltip]");
  if (!el || !el.isConnected || el.matches(":disabled")) return null;
  const text = el.getAttribute("data-tooltip")?.trim();
  if (!text) return null;
  const posAttr = el.getAttribute("data-tooltip-pos");
  const alignAttr = el.getAttribute("data-tooltip-align");
  return {
    anchorEl: el,
    text,
    anchorRect: el.getBoundingClientRect(),
    pos: posAttr === "bottom" ? "bottom" : "top",
    align: alignAttr === "right" ? "right" : alignAttr === "left" ? "left" : "center",
  };
}

export function FloatingTooltip() {
  const [tip, setTip] = useState<TooltipState | null>(null);
  const tipRef = useRef<HTMLDivElement | null>(null);
  const activeTipRef = useRef<TooltipState | null>(null);
  const [coords, setCoords] = useState<{ left: number; top: number }>({ left: -9999, top: -9999 });

  useEffect(() => {
    function applyTip(next: TooltipState | null) {
      const prev = activeTipRef.current;
      if (prev && next && prev.anchorEl === next.anchorEl && prev.text === next.text) {
        return;
      }
      activeTipRef.current = next;
      setCoords({ left: -9999, top: -9999 });
      setTip(next);
    }

    function handleShow(ev: Event) {
      applyTip(readTooltipFromTarget(ev.target));
    }

    function handleHide(ev: Event) {
      if (ev.type === "scroll" || ev.type === "pointerdown" || ev.type === "blur") {
        applyTip(null);
        return;
      }
      if (ev instanceof KeyboardEvent) {
        if (ev.key === "Escape") applyTip(null);
        return;
      }
      if (ev instanceof PointerEvent && ev.relatedTarget instanceof Element) {
        const nextTip = readTooltipFromTarget(ev.relatedTarget);
        if (nextTip) {
          applyTip(nextTip);
          return;
        }
      }
      applyTip(null);
    }

    document.addEventListener("pointerover", handleShow, true);
    document.addEventListener("focusin", handleShow, true);
    document.addEventListener("pointerout", handleHide, true);
    document.addEventListener("focusout", handleHide, true);
    document.addEventListener("pointerdown", handleHide, true);
    document.addEventListener("scroll", handleHide, true);
    document.addEventListener("keydown", handleHide, true);
    window.addEventListener("blur", handleHide);
    return () => {
      document.removeEventListener("pointerover", handleShow, true);
      document.removeEventListener("focusin", handleShow, true);
      document.removeEventListener("pointerout", handleHide, true);
      document.removeEventListener("focusout", handleHide, true);
      document.removeEventListener("pointerdown", handleHide, true);
      document.removeEventListener("scroll", handleHide, true);
      document.removeEventListener("keydown", handleHide, true);
      window.removeEventListener("blur", handleHide);
    };
  }, []);

  useEffect(() => {
    if (!tip) return;
    const anchor = tip.anchorEl;
    const clearIfStale = () => {
      if (!anchor.isConnected || anchor.matches(":disabled") || !anchor.getAttribute("data-tooltip")?.trim()) {
        activeTipRef.current = null;
        setCoords({ left: -9999, top: -9999 });
        setTip(null);
      }
    };
    const attrObserver = new MutationObserver(clearIfStale);
    attrObserver.observe(anchor, {
      attributes: true,
      attributeFilter: ["disabled", "aria-disabled", "data-tooltip"],
    });
    const domObserver = new MutationObserver(clearIfStale);
    domObserver.observe(document.body, { childList: true, subtree: true });
    return () => {
      attrObserver.disconnect();
      domObserver.disconnect();
    };
  }, [tip]);

  useLayoutEffect(() => {
    if (!tip || !tipRef.current) return;
    const box = tipRef.current.getBoundingClientRect();
    const width = box.width || 220;
    const height = box.height || 30;
    const margin = 8;
    const vw = window.innerWidth || 1280;
    const vh = window.innerHeight || 800;

    let left = tip.anchorRect.left + tip.anchorRect.width / 2 - width / 2;
    let top = tip.pos === "bottom" ? tip.anchorRect.bottom + 7 : tip.anchorRect.top - height - 7;

    if (tip.align === "right") {
      left = tip.anchorRect.right - width;
    } else if (tip.align === "left") {
      left = tip.anchorRect.right + 8;
      top = tip.anchorRect.top + tip.anchorRect.height / 2 - height / 2;
    }

    if (top + height > vh - margin) {
      top = tip.anchorRect.top - height - 7;
    }
    if (top < margin) {
      top = Math.min(vh - height - margin, tip.anchorRect.bottom + 7);
    }
    left = Math.max(margin, Math.min(left, vw - width - margin));
    top = Math.max(margin, Math.min(top, vh - height - margin));
    setCoords({ left: Math.round(left), top: Math.round(top) });
  }, [tip]);

  if (!tip) return null;

  return (
    <div
      ref={tipRef}
      role="tooltip"
      className="floating-tooltip"
      style={{ left: `${coords.left}px`, top: `${coords.top}px` }}
    >
      {tip.text}
    </div>
  );
}
