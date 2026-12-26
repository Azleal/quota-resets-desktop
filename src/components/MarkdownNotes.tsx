import type { ReactNode } from "react";
import { desktopApi, normalizeSafeOfficialUrl } from "../lib/tauri";

export interface MarkdownNotesProps {
  content: string;
  className?: string;
}

interface ListEntry {
  indent: number;
  ordered: boolean;
  text: string;
  children: ListEntry[];
}

function renderInline(text: string, keyPrefix: string): ReactNode[] {
  const nodes: ReactNode[] = [];
  let cursor = 0;
  let tokenIdx = 0;

  while (cursor < text.length) {
    const rest = text.slice(cursor);

    if (rest.startsWith("`")) {
      const end = rest.indexOf("`", 1);
      if (end > 1) {
        nodes.push(
          <code key={`${keyPrefix}-c-${tokenIdx++}`} className="md-inline-code">
            {rest.slice(1, end)}
          </code>,
        );
        cursor += end + 1;
        continue;
      }
    }

    if (rest.startsWith("**") || rest.startsWith("__")) {
      const delim = rest.slice(0, 2);
      const end = rest.indexOf(delim, 2);
      if (end > 2) {
        const inner = rest.slice(2, end);
        nodes.push(
          <strong key={`${keyPrefix}-b-${tokenIdx++}`}>
            {renderInline(inner, `${keyPrefix}-b${tokenIdx}`)}
          </strong>,
        );
        cursor += end + 2;
        continue;
      }
    }

    if (rest.startsWith("*") && !rest.startsWith("* ")) {
      const end = rest.indexOf("*", 1);
      if (end > 1) {
        const inner = rest.slice(1, end);
        nodes.push(
          <em key={`${keyPrefix}-i-${tokenIdx++}`}>
            {renderInline(inner, `${keyPrefix}-i${tokenIdx}`)}
          </em>,
        );
        cursor += end + 1;
        continue;
      }
    }

    if (rest.startsWith("[")) {
      const linkMatch = rest.match(/^\[([^\]]+)\]\(([^)\s]+)\)/);
      if (linkMatch) {
        const label = linkMatch[1]!;
        const href = linkMatch[2]!;
        const safeUrl = normalizeSafeOfficialUrl(href);
        if (safeUrl) {
          nodes.push(
            <button
              key={`${keyPrefix}-l-${tokenIdx++}`}
              type="button"
              className="link-btn md-inline-link"
              onClick={() => void desktopApi.openExternalUrl(safeUrl)}
            >
              {label}
            </button>,
          );
        } else {
          nodes.push(
            <span key={`${keyPrefix}-l-${tokenIdx++}`} className="md-link-text">
              {label}
            </span>,
          );
        }
        cursor += linkMatch[0].length;
        continue;
      }
    }

    const nextSpecial = rest.slice(1).search(/[`*_[]/);
    if (nextSpecial === -1) {
      nodes.push(rest);
      break;
    }
    nodes.push(rest.slice(0, nextSpecial + 1));
    cursor += nextSpecial + 1;
  }

  return nodes;
}

function parseListTree(
  lines: string[],
  startIdx: number,
): { entries: ListEntry[]; nextIdx: number; ordered: boolean } {
  const flat: Array<{ indent: number; ordered: boolean; text: string }> = [];
  let idx = startIdx;

  while (idx < lines.length) {
    const raw = lines[idx]!;
    const ulMatch = raw.match(/^(\s*)[-*+]\s+(.+)$/);
    const olMatch = raw.match(/^(\s*)\d+\.\s+(.+)$/);
    if (ulMatch) {
      flat.push({ indent: ulMatch[1]!.length, ordered: false, text: ulMatch[2]! });
      idx += 1;
      continue;
    }
    if (olMatch) {
      flat.push({ indent: olMatch[1]!.length, ordered: true, text: olMatch[2]! });
      idx += 1;
      continue;
    }
    if (!raw.trim()) {
      const nextNonBlank = lines.slice(idx + 1).find((line) => line.trim().length > 0);
      if (nextNonBlank && /^\s*(?:[-*+]|\d+\.)\s+/.test(nextNonBlank)) {
        idx += 1;
        continue;
      }
    }
    break;
  }

  const root: ListEntry[] = [];
  const stack: ListEntry[] = [];
  for (const item of flat) {
    const node: ListEntry = { ...item, children: [] };
    while (stack.length > 0 && item.indent <= stack[stack.length - 1]!.indent) {
      stack.pop();
    }
    if (stack.length === 0) {
      root.push(node);
    } else {
      stack[stack.length - 1]!.children.push(node);
    }
    stack.push(node);
  }

  return {
    entries: root,
    nextIdx: idx,
    ordered: root[0]?.ordered ?? false,
  };
}

function renderListEntries(entries: ListEntry[], ordered: boolean, keyPrefix: string): ReactNode {
  const Tag = ordered ? "ol" : "ul";
  return (
    <Tag key={keyPrefix} className="md-list">
      {entries.map((entry, idx) => (
        <li key={`${keyPrefix}-${idx}`}>
          {renderInline(entry.text, `${keyPrefix}-${idx}`)}
          {entry.children.length > 0
            ? renderListEntries(
                entry.children,
                entry.children[0]!.ordered,
                `${keyPrefix}-${idx}-sub`,
              )
            : null}
        </li>
      ))}
    </Tag>
  );
}

export function MarkdownNotes({ content, className }: MarkdownNotesProps) {
  const lines = content.replace(/\r\n/g, "\n").split("\n");
  const blocks: ReactNode[] = [];
  let idx = 0;
  let blockKey = 0;

  while (idx < lines.length) {
    const line = lines[idx]!;
    const trimmed = line.trim();

    if (!trimmed) {
      idx += 1;
      continue;
    }

    if (trimmed.startsWith("```")) {
      const codeLines: string[] = [];
      idx += 1;
      while (idx < lines.length && !lines[idx]!.trim().startsWith("```")) {
        codeLines.push(lines[idx]!);
        idx += 1;
      }
      if (idx < lines.length) idx += 1;
      blocks.push(
        <pre key={`b-${blockKey++}`} className="md-code-block">
          <code>{codeLines.join("\n")}</code>
        </pre>,
      );
      continue;
    }

    const headingMatch = trimmed.match(/^(#{1,4})\s+(.+)$/);
    if (headingMatch) {
      const level = headingMatch[1]!.length;
      const text = headingMatch[2]!;
      blocks.push(
        <div key={`b-${blockKey++}`} role="heading" aria-level={level + 2} className={`md-heading md-h${level}`}>
          {renderInline(text, `h-${blockKey}`)}
        </div>,
      );
      idx += 1;
      continue;
    }

    if (/^(?:-{3,}|\*{3,}|_{3,})$/.test(trimmed)) {
      blocks.push(<hr key={`b-${blockKey++}`} className="md-hr" />);
      idx += 1;
      continue;
    }

    if (trimmed.startsWith(">")) {
      const quoteLines: string[] = [];
      while (idx < lines.length && lines[idx]!.trim().startsWith(">")) {
        quoteLines.push(lines[idx]!.trim().replace(/^>\s?/, ""));
        idx += 1;
      }
      blocks.push(
        <blockquote key={`b-${blockKey++}`} className="md-quote">
          {renderInline(quoteLines.join(" "), `q-${blockKey}`)}
        </blockquote>,
      );
      continue;
    }

    if (/^\s*(?:[-*+]|\d+\.)\s+/.test(line)) {
      const { entries, nextIdx, ordered } = parseListTree(lines, idx);
      blocks.push(renderListEntries(entries, ordered, `l-${blockKey++}`));
      idx = nextIdx;
      continue;
    }

    const paraLines: string[] = [];
    while (idx < lines.length) {
      const cur = lines[idx]!;
      const curTrimmed = cur.trim();
      if (
        !curTrimmed ||
        curTrimmed.startsWith("```") ||
        curTrimmed.startsWith(">") ||
        /^#{1,4}\s+/.test(curTrimmed) ||
        /^(?:-{3,}|\*{3,}|_{3,})$/.test(curTrimmed) ||
        /^\s*(?:[-*+]|\d+\.)\s+/.test(cur)
      ) {
        break;
      }
      paraLines.push(curTrimmed);
      idx += 1;
    }
    blocks.push(
      <p key={`b-${blockKey++}`} className="md-p">
        {renderInline(paraLines.join(" "), `p-${blockKey}`)}
      </p>,
    );
  }

  return <div className={`md-notes ${className ?? ""}`.trim()}>{blocks}</div>;
}
