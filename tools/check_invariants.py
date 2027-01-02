#!/usr/bin/env python3
"""
Quota Resets Desktop 仓库工程门禁检查器。

用于 Git pre-commit / pre-push hook 及手工预检，执行以下确定性检查：
1. 源码文件行数硬性上限（Rust/TS/JS/MJS/Py <= 800，UI 组件 TSX/JSX/Vue <= 600）；
2. 容器基础镜像零 Alpine 门禁；
3. 全仓 Markdown 本地相对链接零死链校验；
4. 敏感文件与密钥凭证防误提交拦截；
5. Python 源码基础语法预检（py_compile）。
"""

from __future__ import annotations

import argparse
import os
import posixpath
import py_compile
import re
import subprocess
import sys
import urllib.parse
from typing import Iterable, List, Optional, Sequence, Tuple

LINE_LIMITS = {
    ".rs": 800,
    ".go": 800,
    ".vue": 600,
    ".ts": 800,
    ".tsx": 600,
    ".js": 800,
    ".mjs": 800,
    ".cjs": 800,
    ".jsx": 600,
    ".py": 800,
}

IGNORED_DIRS = {
    ".git",
    ".pnpm-store",
    "node_modules",
    "dist",
    "build",
    "target",
    "gen",
    ".venv",
    "venv",
    "__pycache__",
    "coverage",
    "tmp",
}

SENSITIVE_BASENAME_PATTERNS = (
    re.compile(r"^\.env(?:\.(?!example$|sample$|template$).+)?$"),
    re.compile(r"^\.dev\.vars(?:\.(?!example$|sample$|template$).+)?$"),
    re.compile(r"^credentials.*$", re.IGNORECASE),
)

SENSITIVE_EXTENSIONS = {
    ".key",
    ".pem",
    ".p12",
    ".pfx",
    ".db",
    ".sqlite",
    ".sqlite3",
    ".sqlite3-wal",
    ".sqlite3-shm",
}

ALPINE_IMAGE_RE = re.compile(r"^\s*FROM\s+(?:--\S+\s+)*([^\s]*alpine[^\s]*)", re.IGNORECASE)
HARDCODED_UA_RE = re.compile(r'"quota-resets-desktop/\d+\.\d+(?:\.\d+)?"')
MD_LINK_RE = re.compile(r"\[[^\]]+\]\(([^)]+)\)")
FENCED_CODE_RE = re.compile(r"```[\s\S]*?```")


def get_staged_files(root_dir: str) -> List[str]:
    """返回 Git 暂存区中新增/修改/重命名的相对路径列表。"""
    out = subprocess.check_output(
        ["git", "-c", "core.quotepath=false", "diff", "--cached", "--name-only", "--diff-filter=ACMR"],
        cwd=root_dir,
        text=True,
    )
    return [line.strip() for line in out.splitlines() if line.strip()]


def get_tracked_files(root_dir: str) -> List[str]:
    """返回 Git 已跟踪文件列表（若非 Git 仓库则回退为空列表）。"""
    try:
        out = subprocess.check_output(
            ["git", "-c", "core.quotepath=false", "ls-files"],
            cwd=root_dir,
            stderr=subprocess.DEVNULL,
            text=True,
        )
        return [line.strip() for line in out.splitlines() if line.strip()]
    except (subprocess.SubprocessError, FileNotFoundError):
        return []


def iter_repo_files(root_dir: str) -> List[str]:
    """遍历仓库内所有非忽略目录下的文件相对路径。"""
    files: List[str] = []
    for dirpath, dirnames, filenames in os.walk(root_dir):
        dirnames[:] = sorted(d for d in dirnames if d not in IGNORED_DIRS)
        for name in sorted(filenames):
            full_path = os.path.join(dirpath, name)
            files.append(os.path.relpath(full_path, root_dir))
    return files


def check_line_limits(root_dir: str, rel_files: Iterable[str]) -> List[str]:
    """校验源码文件行数上限。"""
    errors: List[str] = []
    for rel_path in rel_files:
        if rel_path.endswith(".d.ts"):
            continue
        ext = os.path.splitext(rel_path)[1].lower()
        limit = LINE_LIMITS.get(ext)
        if limit is None:
            continue
        full_path = os.path.join(root_dir, rel_path)
        if not os.path.isfile(full_path):
            continue
        with open(full_path, "r", encoding="utf-8", errors="ignore") as fp:
            line_count = sum(1 for _ in fp)
        if line_count > limit:
            errors.append(f"[行数超限] {rel_path}: {line_count} 行 > 上限 {limit} 行")
    return errors


def _is_container_config(rel_path: str) -> bool:
    name = os.path.basename(rel_path)
    return (
        name.startswith("Dockerfile")
        or name.endswith(".dockerfile")
        or name in {"compose.yml", "compose.yaml"}
        or (name.startswith("docker-compose") and name.endswith((".yml", ".yaml")))
    )


def check_alpine_images(root_dir: str, rel_files: Iterable[str]) -> List[str]:
    """校验容器配置中不得出现 Alpine 基础镜像。"""
    errors: List[str] = []
    for rel_path in rel_files:
        if not _is_container_config(rel_path):
            continue
        full_path = os.path.join(root_dir, rel_path)
        if not os.path.isfile(full_path):
            continue
        with open(full_path, "r", encoding="utf-8", errors="ignore") as fp:
            for idx, line in enumerate(fp, start=1):
                if line.lstrip().startswith("#"):
                    continue
                match = ALPINE_IMAGE_RE.match(line)
                if match:
                    errors.append(f"[零Alpine违规] {rel_path}:{idx}: 命中基础镜像 '{match.group(1)}'")
                elif re.match(r"^\s*image\s*:\s*.*alpine", line, re.IGNORECASE):
                    errors.append(f"[零Alpine违规] {rel_path}:{idx}: Compose 命中 Alpine 镜像")
    return errors


def check_sensitive_files(rel_files: Iterable[str]) -> List[str]:
    """校验待检查文件列表是否包含敏感凭证或本地数据库文件。"""
    errors: List[str] = []
    for rel_path in rel_files:
        base = os.path.basename(rel_path)
        ext = os.path.splitext(base)[1].lower()
        if ext in SENSITIVE_EXTENSIONS or any(p.match(base) for p in SENSITIVE_BASENAME_PATTERNS):
            errors.append(f"[敏感文件拦截] 禁止提交敏感/持久化文件: {rel_path}")
    return errors


def check_markdown_dead_links(root_dir: str, rel_files: Optional[Iterable[str]] = None) -> List[str]:
    """校验 Markdown 文件中的本地相对链接有效性。"""
    errors: List[str] = []
    real_root = os.path.realpath(root_dir)
    candidates = list(rel_files) if rel_files is not None else iter_repo_files(real_root)

    for rel_path in candidates:
        if not rel_path.lower().endswith(".md"):
            continue
        full_path = os.path.join(real_root, rel_path)
        if not os.path.isfile(full_path):
            continue
        with open(full_path, "r", encoding="utf-8", errors="ignore") as fp:
            raw_content = fp.read()
        content = FENCED_CODE_RE.sub("", raw_content)
        doc_dir = os.path.dirname(full_path)

        for raw_target in MD_LINK_RE.findall(content):
            parts = raw_target.strip().split()
            if not parts:
                continue
            link = parts[0]
            if link.startswith(("http://", "https://", "mailto:", "#", "tel:")):
                continue
            path_part = urllib.parse.unquote(link.split("#")[0])
            if not path_part:
                continue
            if path_part.startswith("file://") or os.path.isabs(path_part):
                errors.append(f"[非相对路径链接] {rel_path} -> {link}")
                continue
            resolved = os.path.realpath(os.path.join(doc_dir, posixpath.normpath(path_part)))
            try:
                in_repo = os.path.commonpath([real_root, resolved]) == real_root
            except ValueError:
                in_repo = False
            if not in_repo or not os.path.exists(resolved):
                errors.append(f"[死链] {rel_path} -> {link}")
    return errors


def check_hardcoded_user_agent(root_dir: str, rel_files: Iterable[str]) -> List[str]:
    """禁止在 Rust 源码中硬编码版本号 User-Agent（须使用 constants::APP_USER_AGENT）。"""
    errors: List[str] = []
    for rel_path in rel_files:
        norm = rel_path.replace("\\", "/")
        if not norm.startswith("src-tauri/src/") or not norm.endswith(".rs"):
            continue
        full_path = os.path.join(root_dir, rel_path)
        if not os.path.isfile(full_path):
            continue
        with open(full_path, "r", encoding="utf-8", errors="ignore") as fp:
            for idx, line in enumerate(fp, start=1):
                match = HARDCODED_UA_RE.search(line)
                if match:
                    errors.append(
                        f"[硬编码UA版本] {rel_path}:{idx}: {match.group(0)} 应改为 constants::APP_USER_AGENT"
                    )
    return errors


def check_python_syntax(root_dir: str, rel_files: Iterable[str]) -> List[str]:
    """对 Python 源码执行基础编译语法检查。"""
    errors: List[str] = []
    for rel_path in rel_files:
        if not rel_path.endswith(".py"):
            continue
        full_path = os.path.join(root_dir, rel_path)
        if not os.path.isfile(full_path):
            continue
        try:
            py_compile.compile(full_path, doraise=True)
        except py_compile.PyCompileError as exc:
            errors.append(f"[Python语法错误] {rel_path}: {exc.msg}")
    return errors


def run_all_checks(root_dir: str, staged_only: bool = False) -> Tuple[List[str], int]:
    """执行全套确定性门禁并返回 (错误列表, 检查文件数)。"""
    all_repo_files = iter_repo_files(root_dir)
    target_files = get_staged_files(root_dir) if staged_only else all_repo_files

    errors: List[str] = []
    if staged_only:
        errors.extend(check_sensitive_files(target_files))
    else:
        errors.extend(check_sensitive_files(get_tracked_files(root_dir)))
    errors.extend(check_line_limits(root_dir, target_files))
    errors.extend(check_alpine_images(root_dir, target_files))
    errors.extend(check_hardcoded_user_agent(root_dir, target_files))
    errors.extend(check_python_syntax(root_dir, target_files))
    errors.extend(check_markdown_dead_links(root_dir, all_repo_files))
    return errors, len(target_files)


def main(argv: Optional[Sequence[str]] = None) -> int:
    parser = argparse.ArgumentParser(description="Quota Resets Desktop 工程门禁检查")
    parser.add_argument("--staged", action="store_true", help="仅针对暂存区变更文件检查（Markdown 仍全仓扫描）")
    parser.add_argument("--with-desktop", action="store_true", help="额外执行 typecheck/lint/vitest 与 cargo clippy/test")
    parser.add_argument("--root", default=os.path.abspath(os.path.join(os.path.dirname(__file__), "..")), help="仓库根目录")
    args = parser.parse_args(argv)

    root_dir = os.path.realpath(args.root)
    errors, checked_count = run_all_checks(root_dir, staged_only=args.staged)
    if errors:
        print("❌ [工程门禁未通过] 发现以下违规项：", file=sys.stderr)
        for err in errors:
            print(f"  - {err}", file=sys.stderr)
        return 1

    if args.with_desktop and os.path.isfile(os.path.join(root_dir, "package.json")):
        for cmd in (
            ["pnpm", "typecheck"],
            ["pnpm", "lint"],
            ["pnpm", "test"],
            ["cargo", "clippy", "--manifest-path", "src-tauri/Cargo.toml", "--all-targets", "--", "-D", "warnings"],
            ["cargo", "test", "--manifest-path", "src-tauri/Cargo.toml"],
        ):
            proc = subprocess.run(cmd, cwd=root_dir, check=False)
            if proc.returncode != 0:
                print(f"❌ [工程门禁未通过] 桌面工程命令失败: {' '.join(cmd)}", file=sys.stderr)
                return proc.returncode

    scope = "暂存区变更" if args.staged else "全仓"
    for rel_path in (get_staged_files(root_dir) if args.staged else iter_repo_files(root_dir)):
        if rel_path.lower().endswith(".css"):
            full_path = os.path.join(root_dir, rel_path)
            if os.path.isfile(full_path):
                with open(full_path, "r", encoding="utf-8", errors="ignore") as fp:
                    css_lines = sum(1 for _ in fp)
                if css_lines > 1000:
                    print(
                        f"⚠️  [CSS体积提示] {rel_path}: {css_lines} 行 > 建议上限 1000 行（非阻塞）",
                        file=sys.stderr,
                    )
    print(f"✅ [工程门禁通过] 已检查 {scope} {checked_count} 个文件，零违规。")
    return 0


if __name__ == "__main__":
    sys.exit(main())
