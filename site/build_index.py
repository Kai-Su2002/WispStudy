#!/usr/bin/env python3
"""Zero-dependency build companion for site/build.sh.

Generates into the built output folder:
  - nav-zh.json, nav-en.json       : 5-phase × 27-tutorial shelf navigation tree
  - search-zh.json, search-en.json : full-text, section-level search index
  - sitemap.xml, robots.txt        : bilingual sitemap with hreflang alternates
  - llms.txt, llms-full.txt, llms-zh.txt : LLM-friendly documentation index
  - Per-page SEO enrichment (canonical, Open Graph, Twitter Card, JSON-LD)
    injected into the built HTML files without bloating source files compiled
    into wisp_core via include_str!.
"""

from __future__ import annotations

import datetime
import html
import json
import os
import re
import subprocess
import sys
from html.parser import HTMLParser
from pathlib import Path
from typing import Dict, List, Optional, Tuple
from urllib.parse import urljoin
from xml.sax.saxutils import escape as xml_escape

BASE_URL = "https://xuzhougeng.github.io/WispStudy/"
VOID_TAGS = {
    "area", "base", "br", "col", "embed", "hr", "img", "input",
    "link", "meta", "param", "source", "track", "wbr",
}


class Node:
    __slots__ = ("tag", "attrs", "children", "text")

    def __init__(
        self,
        tag: str,
        attrs: Optional[Dict[str, str]] = None,
        text: str = "",
    ) -> None:
        self.tag = tag
        self.attrs = attrs or {}
        self.children: List["Node"] = []
        self.text = text

    def has_class(self, name: str) -> bool:
        cls = self.attrs.get("class", "")
        return name in cls.split()

    def get_text(self, skip_tags: Tuple[str, ...] = ()) -> str:
        if self.tag == "#text":
            return self.text
        if self.tag in skip_tags:
            return ""
        parts = []
        for child in self.children:
            t = child.get_text(skip_tags=skip_tags)
            if t:
                parts.append(t)
                if child.tag == "b" and self.has_class("proof") or child.tag == "b" and self.has_class("note"):
                    parts.append(": ")
        return "".join(parts)

    def find(self, predicate) -> Optional["Node"]:
        if predicate(self):
            return self
        for child in self.children:
            hit = child.find(predicate)
            if hit is not None:
                return hit
        return None

    def find_all(self, predicate) -> List["Node"]:
        out: List[Node] = []
        if predicate(self):
            out.append(self)
        for child in self.children:
            out.extend(child.find_all(predicate))
        return out


class TreeBuilder(HTMLParser):
    def __init__(self) -> None:
        super().__init__(convert_charrefs=True)
        self.root = Node("#root")
        self.stack: List[Node] = [self.root]
        self._skip: Optional[str] = None

    def handle_starttag(self, tag: str, attrs: List[Tuple[str, Optional[str]]]) -> None:
        tag = tag.lower()
        if self._skip:
            return
        if tag in ("script", "style"):
            self._skip = tag
            return
        attr_map = {k.lower(): (v if v is not None else "") for k, v in attrs}
        node = Node(tag, attr_map)
        self.stack[-1].children.append(node)
        if tag not in VOID_TAGS:
            self.stack.append(node)

    def handle_startendtag(self, tag: str, attrs: List[Tuple[str, Optional[str]]]) -> None:
        tag = tag.lower()
        if self._skip or tag in ("script", "style"):
            return
        attr_map = {k.lower(): (v if v is not None else "") for k, v in attrs}
        self.stack[-1].children.append(Node(tag, attr_map))

    def handle_endtag(self, tag: str) -> None:
        tag = tag.lower()
        if self._skip:
            if tag == self._skip:
                self._skip = None
            return
        for i in range(len(self.stack) - 1, 0, -1):
            if self.stack[i].tag == tag:
                del self.stack[i:]
                break

    def handle_data(self, data: str) -> None:
        if self._skip or not data:
            return
        self.stack[-1].children.append(Node("#text", text=data))


def parse_html(content: str) -> Node:
    parser = TreeBuilder()
    parser.feed(content)
    parser.close()
    return parser.root


def clean_ws(text: str) -> str:
    return re.sub(r"\s+", " ", text).strip()


def short_title(title: str) -> str:
    cuts = [pos for sep in ("：", ": ") if (pos := title.find(sep)) != -1]
    return title[: min(cuts)].strip() if cuts else title.strip()


def meta_content(root: Node, name: str) -> str:
    node = root.find(lambda n: n.tag == "meta" and n.attrs.get("name") == name)
    return node.attrs.get("content", "").strip() if node else ""


def page_title(root: Node) -> str:
    node = root.find(lambda n: n.tag == "title")
    return clean_ws(node.get_text()) if node else ""


def git_lastmod(repo_root: Path, file_path: Path) -> str:
    try:
        res = subprocess.run(
            ["git", "-C", str(repo_root), "log", "-1", "--format=%cs", "--", str(file_path)],
            capture_output=True,
            text=True,
            timeout=5,
            check=False,
        )
        day = res.stdout.strip()
        if re.match(r"^\d{4}-\d{2}-\d{2}$", day):
            return day
    except Exception:
        pass
    mtime = os.path.getmtime(file_path)
    return datetime.date.fromtimestamp(mtime).isoformat()


def parse_shelf(shelf_html: str, is_en: bool) -> Dict[str, object]:
    root = parse_html(shelf_html)
    main = root.find(lambda n: n.tag == "main")
    parts_out: List[Dict[str, object]] = []
    if not main:
        return {"parts": parts_out}
    part_ids = ["collect", "read", "organise", "write", "follow"]
    for idx, sec in enumerate(main.find_all(lambda n: n.tag == "section" and n.has_class("shelf-part"))):
        h2 = sec.find(lambda n: n.tag == "h2")
        num_node = h2.find(lambda n: n.tag == "small") if h2 else None
        part_num = clean_ws(num_node.get_text()) if num_node else str(idx + 1)
        part_name = clean_ws(h2.get_text(skip_tags=("small",))) if h2 else ""
        entries_out: List[Dict[str, object]] = []
        for a in sec.find_all(lambda n: n.tag == "a" and n.has_class("entry")):
            href = a.attrs.get("href", "")
            slug = href.removesuffix(".html")
            num_el = a.find(lambda n: n.tag == "span" and n.has_class("num"))
            h3 = a.find(lambda n: n.tag == "h3")
            p = a.find(lambda n: n.tag == "p")
            dl = a.find(lambda n: n.tag == "dl")
            dds = [clean_ws(dd.get_text()) for dd in (dl.find_all(lambda n: n.tag == "dd") if dl else [])]
            needs = dds[0] if len(dds) > 0 else ""
            time_str = dds[1] if len(dds) > 1 else ""
            title = clean_ws(h3.get_text()) if h3 else slug
            no_model = (
                "不需要模型" in needs
                or "no model" in needs.lower()
                or slug in ("migrate", "pdf", "pages", "share")
            )
            entries_out.append({
                "slug": slug,
                "num": clean_ws(num_el.get_text()) if num_el else "",
                "title": title,
                "short": short_title(title),
                "summary": clean_ws(p.get_text()) if p else "",
                "needs": needs,
                "time": time_str,
                "noModel": no_model,
            })
        parts_out.append({
            "id": part_ids[idx] if idx < len(part_ids) else f"part-{idx + 1}",
            "num": part_num,
            "name": part_name,
            "entries": entries_out,
        })
    return {"parts": parts_out}


def collect_section_text(section: Node) -> str:
    pieces: List[str] = []

    def walk(node: Node) -> None:
        if node.tag == "h2":
            return
        if node.tag in ("p", "h3", "h4", "li", "figcaption", "caption", "td", "th"):
            t = clean_ws(node.get_text())
            if t:
                pieces.append(t)
            return
        if node.tag == "aside":
            t = clean_ws(node.get_text())
            if t:
                pieces.append(t)
            return
        if node.tag == "blockquote":
            t = clean_ws(node.get_text())
            if t:
                pieces.append(t)
            return
        if node.tag == "figure" and node.has_class("code"):
            cap = node.find(lambda n: n.tag == "figcaption")
            pre = node.find(lambda n: n.tag == "pre")
            t = clean_ws((cap.get_text() if cap else "") + " " + (pre.get_text() if pre else ""))
            if t:
                pieces.append(t)
            return
        for child in node.children:
            walk(child)

    for child in section.children:
        walk(child)
    return clean_ws(" ".join(pieces))


def extract_first_shot(root: Node, page_rel_dir: str) -> Optional[str]:
    fig = root.find(lambda n: n.tag == "figure" and n.has_class("shot"))
    if not fig:
        return None
    img = fig.find(lambda n: n.tag == "img")
    if not img or not img.attrs.get("src"):
        return None
    page_base = urljoin(BASE_URL, page_rel_dir)
    return urljoin(page_base, img.attrs["src"])


def build_lang_data(
    site_src: Path,
    out_dir: Path,
    is_en: bool,
) -> Tuple[Dict[str, object], List[Dict[str, str]], List[Dict[str, object]]]:
    prefix = "en/" if is_en else ""
    home_src = site_src / (f"{prefix}index.html")
    shelf_src = site_src / (f"{prefix}tutorials/index.html")
    tut_dir = site_src / (f"{prefix}tutorials")

    shelf_html = shelf_src.read_text(encoding="utf-8")
    nav = parse_shelf(shelf_html, is_en)
    slug_meta: Dict[str, Tuple[str, Dict[str, object]]] = {}
    for part in nav["parts"]:
        for entry in part["entries"]:
            slug_meta[entry["slug"]] = (part["name"], entry)

    search_items: List[Dict[str, str]] = []
    llms_pages: List[Dict[str, object]] = []

    # 1. Index homepage: steps, theses, tools, FAQs
    home_html = home_src.read_text(encoding="utf-8")
    home_root = parse_html(home_html)

    # Steps (§1)
    for art in home_root.find_all(lambda n: n.tag == "article" and n.attrs.get("role") == "tabpanel"):
        sec_id = art.attrs.get("id", "")
        h3 = art.find(lambda n: n.tag == "h3")
        letter_el = h3.find(lambda n: n.tag == "i") if h3 else None
        letter = clean_ws(letter_el.get_text()) if letter_el else ""
        title = clean_ws(h3.get_text(skip_tags=("i",))) if h3 else ""
        body = clean_ws(" ".join(
            clean_ws(el.get_text())
            for el in art.find_all(lambda n: n.tag in ("p", "figcaption"))
        ))
        if sec_id and title:
            search_items.append({
                "k": "i",
                "u": f"{prefix}index.html#{sec_id}",
                "g": "Case" if is_en else "案例",
                "n": (f"Fig. 3{letter}" if is_en else f"图 3{letter}") if letter else "",
                "p": "Complete run" if is_en else "一次完整的运行",
                "t": title,
                "b": body,
            })

    # Design theses (§2)
    theses_llms: List[Tuple[str, str, str]] = []
    for li in home_root.find_all(lambda n: n.tag == "li" and n.has_class("thesis")):
        num_el = li.find(lambda n: n.tag == "span" and n.has_class("num"))
        h3 = li.find(lambda n: n.tag == "h3")
        ps: List[str] = []
        for child in li.children:
            if child.tag == "div":
                ps.extend(clean_ws(p.get_text()) for p in child.children if p.tag == "p")
            elif child.tag == "p" and child.has_class("proof"):
                ps.append(clean_ws(child.get_text()))
        num = clean_ws(num_el.get_text()) if num_el else ""
        title = clean_ws(h3.get_text()) if h3 else ""
        body = clean_ws(" ".join(p for p in ps if p))
        if title:
            theses_llms.append((num, title, body))
            search_items.append({
                "k": "i",
                "u": f"{prefix}index.html#ideas",
                "g": "Ideas" if is_en else "理念",
                "n": f"§2.{num}" if num else "§2",
                "p": "Design principles" if is_en else "为什么这样设计",
                "t": title,
                "b": body,
            })

    # CLI / MCP tools (§3)
    tools_llms: List[Tuple[str, bool, str]] = []
    tool_table = home_root.find(lambda n: n.tag == "table" and n.has_class("tool-table"))
    if tool_table:
        for tr in tool_table.find_all(lambda n: n.tag == "tr"):
            th = tr.find(lambda n: n.tag == "th")
            td = tr.find(lambda n: n.tag == "td")
            if not th or not td:
                continue
            code = th.find(lambda n: n.tag == "code")
            is_write = th.find(lambda n: n.tag == "span" and n.has_class("w")) is not None
            name = clean_ws(code.get_text() if code else th.get_text())
            desc = clean_ws(td.get_text())
            if name:
                tools_llms.append((name, is_write, desc))
                search_items.append({
                    "k": "c",
                    "u": f"{prefix}index.html#tools",
                    "g": "Tools" if is_en else "工具",
                    "n": ("write" if is_write else "read") if is_en else ("写" if is_write else "读"),
                    "p": "wisp CLI & MCP",
                    "t": name,
                    "b": desc,
                })

    # FAQ (§4)
    faqs_llms: List[Tuple[str, str, str, str]] = []
    faq_div = home_root.find(lambda n: n.tag == "div" and n.has_class("faq"))
    if faq_div:
        for det in faq_div.find_all(lambda n: n.tag == "details"):
            fid = det.attrs.get("id", "")
            q_badge = det.find(lambda n: n.tag == "span" and n.has_class("q"))
            h3 = det.find(lambda n: n.tag == "h3")
            ans = det.find(lambda n: n.tag == "div" and n.has_class("a"))
            q_num = clean_ws(q_badge.get_text()) if q_badge else ""
            q_text = clean_ws(h3.get_text()) if h3 else ""
            a_text = clean_ws(ans.get_text()) if ans else ""
            if fid and q_text:
                faqs_llms.append((fid, q_num, q_text, a_text))
                search_items.append({
                    "k": "f",
                    "u": f"{prefix}index.html#{fid}",
                    "g": "FAQ" if is_en else "问答",
                    "n": q_num,
                    "p": "Frequently asked" if is_en else "常见问题",
                    "t": q_text,
                    "b": a_text,
                })

    # 2. Index every tutorial and every section in shelf order
    for part in nav["parts"]:
        part_name = part["name"]
        for entry in part["entries"]:
            slug = entry["slug"]
            tpath = tut_dir / f"{slug}.html"
            if not tpath.is_file():
                continue
            thtml = tpath.read_text(encoding="utf-8")
            troot = parse_html(thtml)
            main = troot.find(lambda n: n.tag == "main")
            if not main:
                continue
            lead_el = main.find(lambda n: n.tag == "p" and n.has_class("lead"))
            lead_text = clean_ws(lead_el.get_text()) if lead_el else entry["summary"]

            # Page-level entry (lead_text first so quotes match verbatim on the tutorial page)
            search_items.append({
                "k": "p",
                "u": f"{prefix}tutorials/{slug}.html",
                "g": part_name,
                "n": entry["num"],
                "p": part_name,
                "t": entry["title"],
                "b": clean_ws(f"{lead_text} {entry['summary']}"),
            })

            article = main.find(lambda n: n.tag == "article")
            sections_llms: List[Tuple[str, str, str, str]] = []
            if article:
                for sec in [c for c in article.children if c.tag == "section"]:
                    sid = sec.attrs.get("id", "")
                    h2 = sec.find(lambda n: n.tag == "h2")
                    sec_num_el = h2.find(lambda n: n.tag == "i") if h2 else None
                    sec_num = clean_ws(sec_num_el.get_text()) if sec_num_el else ""
                    sec_title = clean_ws(h2.get_text(skip_tags=("i",))) if h2 else ""
                    sec_body = collect_section_text(sec)
                    if sid and sec_title:
                        sections_llms.append((sid, sec_num, sec_title, sec_body))
                        search_items.append({
                            "k": "t",
                            "u": f"{prefix}tutorials/{slug}.html#{sid}",
                            "g": part_name,
                            "n": f"{entry['num']}.{sec_num}" if sec_num else entry["num"],
                            "p": entry["short"],
                            "t": sec_title,
                            "b": sec_body,
                        })

            llms_pages.append({
                "slug": slug,
                "num": entry["num"],
                "part": part_name,
                "title": entry["title"],
                "short": entry["short"],
                "summary": entry["summary"],
                "lead": lead_text,
                "needs": entry["needs"],
                "time": entry["time"],
                "url": f"{BASE_URL}{prefix}tutorials/{slug}.html",
                "sections": sections_llms,
            })

    # Attach home summaries for llms generation
    nav_meta = {
        "nav": nav,
        "theses": theses_llms,
        "tools": tools_llms,
        "faqs": faqs_llms,
    }
    return nav_meta, search_items, llms_pages


def inject_head_tags(html_text: str, extra_tags: str) -> str:
    if not extra_tags:
        return html_text
    idx = html_text.lower().find("</head>")
    if idx == -1:
        return html_text
    return html_text[:idx] + extra_tags + "\n" + html_text[idx:]


def enrich_built_html(
    repo_root: Path,
    site_src: Path,
    out_dir: Path,
    zh_meta: Dict[str, object],
    en_meta: Dict[str, object],
) -> None:
    """Add canonical, Open Graph, Twitter Card and JSON-LD to built HTML files."""

    for is_en, meta in ((False, zh_meta), (True, en_meta)):
        prefix = "en/" if is_en else ""
        lang_code = "en" if is_en else "zh-CN"
        og_locale = "en_US" if is_en else "zh_CN"
        default_img = f"{BASE_URL}img/{'en/' if is_en else ''}library.png"

        # 1. Home page
        home_out = out_dir / f"{prefix}index.html"
        if home_out.is_file():
            raw = home_out.read_text(encoding="utf-8")
            canonical = f"{BASE_URL}{prefix}"
            tags: List[str] = []
            if 'rel="canonical"' not in raw:
                tags.append(f'<link rel="canonical" href="{canonical}">')
            if 'name="twitter:card"' not in raw:
                tags.append('<meta name="twitter:card" content="summary_large_image">')
            if 'application/ld+json' not in raw:
                software = {
                    "@context": "https://schema.org",
                    "@type": "SoftwareApplication",
                    "name": "Wisp Study",
                    "applicationCategory": "ReferenceApplication",
                    "operatingSystem": "macOS, Windows, Linux",
                    "license": "https://opensource.org/licenses/MIT",
                    "url": canonical,
                    "inLanguage": lang_code,
                    "image": default_img,
                    "offers": {"@type": "Offer", "price": "0", "priceCurrency": "USD"},
                    "description": (
                        "A local-first literature library written in Rust and GPUI. Import in bulk, "
                        "screen with assistant suggestions backed by verbatim quotes, and ask questions with clickable page citations."
                        if is_en else
                        "本地优先的文献库，以 Rust 与 GPUI 原生构建。按检索式成批导入，让助手逐篇读过并给出带原文依据的建议，由你确认；回答带可点开的原文出处。"
                    ),
                }
                faq_entities = [
                    {
                        "@type": "Question",
                        "name": q_text,
                        "acceptedAnswer": {"@type": "Answer", "text": a_text},
                    }
                    for (_fid, _qnum, q_text, a_text) in meta["faqs"]
                ]
                graph = [software]
                if faq_entities:
                    graph.append({
                        "@context": "https://schema.org",
                        "@type": "FAQPage",
                        "inLanguage": lang_code,
                        "mainEntity": faq_entities,
                    })
                ld = json.dumps(graph, ensure_ascii=False, separators=(",", ":")).replace("</", "<\\/")
                tags.append(f'<script type="application/ld+json">{ld}</script>')
            home_out.write_text(inject_head_tags(raw, "\n".join(tags)), encoding="utf-8")

        # 2. Tutorials shelf index
        shelf_out = out_dir / f"{prefix}tutorials/index.html"
        if shelf_out.is_file():
            raw = shelf_out.read_text(encoding="utf-8")
            canonical = f"{BASE_URL}{prefix}tutorials/"
            tags = []
            if 'rel="canonical"' not in raw:
                tags.append(f'<link rel="canonical" href="{canonical}">')
            if 'name="twitter:card"' not in raw:
                tags.append('<meta name="twitter:card" content="summary_large_image">')
            if 'application/ld+json' not in raw:
                items = []
                pos = 1
                for part in meta["nav"]["parts"]:
                    for entry in part["entries"]:
                        items.append({
                            "@type": "ListItem",
                            "position": pos,
                            "name": entry["title"],
                            "url": f"{BASE_URL}{prefix}tutorials/{entry['slug']}.html",
                        })
                        pos += 1
                collection = {
                    "@context": "https://schema.org",
                    "@type": "CollectionPage",
                    "name": "Wisp Study Tutorials" if is_en else "Wisp Study 教程",
                    "url": canonical,
                    "inLanguage": lang_code,
                    "mainEntity": {
                        "@type": "ItemList",
                        "numberOfItems": len(items),
                        "itemListElement": items,
                    },
                }
                crumb = {
                    "@context": "https://schema.org",
                    "@type": "BreadcrumbList",
                    "itemListElement": [
                        {"@type": "ListItem", "position": 1, "name": "Wisp Study", "item": f"{BASE_URL}{prefix}"},
                        {"@type": "ListItem", "position": 2, "name": "Tutorials" if is_en else "教程", "item": canonical},
                    ],
                }
                ld = json.dumps([collection, crumb], ensure_ascii=False, separators=(",", ":")).replace("</", "<\\/")
                tags.append(f'<script type="application/ld+json">{ld}</script>')
            shelf_out.write_text(inject_head_tags(raw, "\n".join(tags)), encoding="utf-8")

        # 3. Every individual tutorial page
        slug_to_part: Dict[str, Tuple[str, Dict[str, object]]] = {}
        for part in meta["nav"]["parts"]:
            for entry in part["entries"]:
                slug_to_part[entry["slug"]] = (part["name"], entry)

        for part in meta["nav"]["parts"]:
            for entry in part["entries"]:
                slug = entry["slug"]
                tut_out = out_dir / f"{prefix}tutorials/{slug}.html"
                tut_src = site_src / f"{prefix}tutorials/{slug}.html"
                if not tut_out.is_file():
                    continue
                raw = tut_out.read_text(encoding="utf-8")
                troot = parse_html(raw)
                title = page_title(troot)
                desc = meta_content(troot, "description") or entry["summary"]
                canonical = f"{BASE_URL}{prefix}tutorials/{slug}.html"
                shot = extract_first_shot(troot, f"{prefix}tutorials/") or default_img
                lastmod = git_lastmod(repo_root, tut_src) if tut_src.is_file() else datetime.date.today().isoformat()

                tags = []
                if 'rel="canonical"' not in raw:
                    tags.append(f'<link rel="canonical" href="{canonical}">')
                if 'property="og:title"' not in raw:
                    tags.extend([
                        '<meta property="og:type" content="article">',
                        '<meta property="og:site_name" content="Wisp Study">',
                        f'<meta property="og:locale" content="{og_locale}">',
                        f'<meta property="og:title" content="{html.escape(title, quote=True)}">',
                        f'<meta property="og:description" content="{html.escape(desc, quote=True)}">',
                        f'<meta property="og:url" content="{canonical}">',
                        f'<meta property="og:image" content="{shot}">',
                    ])
                if 'name="twitter:card"' not in raw:
                    tags.append('<meta name="twitter:card" content="summary_large_image">')
                if 'application/ld+json' not in raw:
                    article_ld = {
                        "@context": "https://schema.org",
                        "@type": "TechArticle",
                        "headline": entry["title"],
                        "description": desc,
                        "url": canonical,
                        "image": shot,
                        "inLanguage": lang_code,
                        "dateModified": lastmod,
                        "articleSection": part["name"],
                        "author": {"@type": "Organization", "name": "Wisp Study", "url": BASE_URL},
                        "isPartOf": {
                            "@type": "CollectionPage",
                            "name": "Wisp Study Tutorials" if is_en else "Wisp Study 教程",
                            "url": f"{BASE_URL}{prefix}tutorials/",
                        },
                    }
                    crumb_ld = {
                        "@context": "https://schema.org",
                        "@type": "BreadcrumbList",
                        "itemListElement": [
                            {"@type": "ListItem", "position": 1, "name": "Wisp Study", "item": f"{BASE_URL}{prefix}"},
                            {"@type": "ListItem", "position": 2, "name": "Tutorials" if is_en else "教程", "item": f"{BASE_URL}{prefix}tutorials/"},
                            {"@type": "ListItem", "position": 3, "name": entry["short"], "item": canonical},
                        ],
                    }
                    ld = json.dumps([article_ld, crumb_ld], ensure_ascii=False, separators=(",", ":")).replace("</", "<\\/")
                    tags.append(f'<script type="application/ld+json">{ld}</script>')
                tut_out.write_text(inject_head_tags(raw, "\n".join(tags)), encoding="utf-8")


def write_sitemap_and_robots(
    repo_root: Path,
    site_src: Path,
    out_dir: Path,
    zh_nav: Dict[str, object],
) -> None:
    pairs: List[Tuple[str, str, Path, Path, str]] = [
        (BASE_URL, f"{BASE_URL}en/", site_src / "index.html", site_src / "en/index.html", "1.0"),
        (
            f"{BASE_URL}tutorials/",
            f"{BASE_URL}en/tutorials/",
            site_src / "tutorials/index.html",
            site_src / "en/tutorials/index.html",
            "0.9",
        ),
    ]
    for part in zh_nav["parts"]:
        for entry in part["entries"]:
            slug = entry["slug"]
            pairs.append((
                f"{BASE_URL}tutorials/{slug}.html",
                f"{BASE_URL}en/tutorials/{slug}.html",
                site_src / f"tutorials/{slug}.html",
                site_src / f"en/tutorials/{slug}.html",
                "0.8",
            ))

    lines = [
        '<?xml version="1.0" encoding="UTF-8"?>',
        '<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9" xmlns:xhtml="http://www.w3.org/1999/xhtml">',
    ]
    for zh_url, en_url, zh_file, en_file, prio in pairs:
        zh_mod = git_lastmod(repo_root, zh_file) if zh_file.is_file() else datetime.date.today().isoformat()
        en_mod = git_lastmod(repo_root, en_file) if en_file.is_file() else zh_mod
        for loc, mod in ((zh_url, zh_mod), (en_url, en_mod)):
            lines.append("  <url>")
            lines.append(f"    <loc>{xml_escape(loc)}</loc>")
            lines.append(f"    <lastmod>{mod}</lastmod>")
            lines.append(f"    <priority>{prio}</priority>")
            lines.append(f'    <xhtml:link rel="alternate" hreflang="zh-CN" href="{xml_escape(zh_url)}"/>')
            lines.append(f'    <xhtml:link rel="alternate" hreflang="en" href="{xml_escape(en_url)}"/>')
            lines.append(f'    <xhtml:link rel="alternate" hreflang="x-default" href="{xml_escape(zh_url)}"/>')
            lines.append("  </url>")
    lines.append("</urlset>")
    (out_dir / "sitemap.xml").write_text("\n".join(lines) + "\n", encoding="utf-8")

    robots = f"User-agent: *\nAllow: /\n\nSitemap: {BASE_URL}sitemap.xml\n"
    (out_dir / "robots.txt").write_text(robots, encoding="utf-8")


def write_llms_files(
    out_dir: Path,
    zh_meta: Dict[str, object],
    en_meta: Dict[str, object],
    zh_pages: List[Dict[str, object]],
    en_pages: List[Dict[str, object]],
) -> None:
    # 1. llms.txt (concise directory following llmstxt.org conventions)
    lines = [
        "# Wisp Study",
        "",
        "> A local-first literature library written in Rust and GPUI (macOS, Windows, Linux; MIT license). "
        "Import papers in bulk from PubMed, Europe PMC, Crossref or arXiv, let an LLM assistant screen and extract "
        "with verbatim quotes while keeping every final judgment yours, read PDFs side-by-side with translations and "
        "clickable page citations, write and revise manuscripts, and expose the exact same library over CLI (`wisp`) and MCP.",
        "",
        "## Overview",
        f"- [Project Home (English)]({BASE_URL}en/): Complete run walkthrough, design principles, CLI/MCP tools, FAQ, and downloads.",
        f"- [项目主页（中文）]({BASE_URL}): 完整运行记录、设计理念、命令行与 MCP 工具、常见问题与下载。",
        f"- [Full Documentation Compendium (English Markdown)]({BASE_URL}llms-full.txt): All 27 tutorials, design principles, tools and FAQ in one plain-text file.",
        f"- [完整文档汇编（中文 Markdown）]({BASE_URL}llms-zh.txt): 全部 27 篇教程、设计理念、工具一览与问答全文。",
        "",
        "## Design Principles",
    ]
    for num, title, body in en_meta["theses"]:
        lines.append(f"- **{num}. {title}**: {body}")
    lines.append("")
    lines.append("## CLI & MCP Tools (`wisp` / `wisp mcp`)")
    for name, is_write, desc in en_meta["tools"]:
        rw = " (write)" if is_write else " (read-only)"
        lines.append(f"- `{name}`{rw}: {desc}")
    lines.append("")
    lines.append("## Tutorials (English)")
    for part in en_meta["nav"]["parts"]:
        lines.append(f"### {part['num']}. {part['name']}")
        for entry in part["entries"]:
            lines.append(f"- [{entry['num']} · {entry['title']}]({BASE_URL}en/tutorials/{entry['slug']}.html): {entry['summary']}")
        lines.append("")

    lines.append("## 教程目录（中文）")
    for part in zh_meta["nav"]["parts"]:
        lines.append(f"### {part['num']}、{part['name']}")
        for entry in part["entries"]:
            lines.append(f"- [{entry['num']} · {entry['title']}]({BASE_URL}tutorials/{entry['slug']}.html): {entry['summary']}")
        lines.append("")

    lines.append("## FAQ")
    for fid, qnum, q_text, _a_text in en_meta["faqs"]:
        lines.append(f"- [{qnum}: {q_text}]({BASE_URL}en/index.html#{fid})")
    lines.append("")

    (out_dir / "llms.txt").write_text("\n".join(lines), encoding="utf-8")

    # 2. Full plain-text Markdown compendiums (EN and ZH)
    for is_en, filename, meta, pages in (
        (True, "llms-full.txt", en_meta, en_pages),
        (False, "llms-zh.txt", zh_meta, zh_pages),
    ):
        out = [
            "# Wisp Study — Complete Documentation" if is_en else "# Wisp Study — 完整文档",
            "",
            f"Source: {BASE_URL}{'en/' if is_en else ''}",
            "",
            "## Design Principles" if is_en else "## 设计理念",
        ]
        for num, title, body in meta["theses"]:
            out.append(f"### {num}. {title}\n{body}\n")
        out.append("## CLI & MCP Tools" if is_en else "## 命令行与 MCP 工具")
        for name, is_write, desc in meta["tools"]:
            tag = (" [write]" if is_write else "") if is_en else (" [写]" if is_write else "")
            out.append(f"- `{name}`{tag}: {desc}")
        out.append("")
        out.append("## FAQ" if is_en else "## 常见问题")
        for _fid, qnum, q_text, a_text in meta["faqs"]:
            out.append(f"### {qnum}. {q_text}\n{a_text}\n")
        out.append("## Tutorials" if is_en else "## 全部教程")
        for page in pages:
            out.append(f"### {page['num']} · {page['title']}")
            out.append(f"URL: {page['url']}")
            out.append(f"{'Category' if is_en else '分类'}: {page['part']} | {'Needs' if is_en else '需要'}: {page['needs']} | {'Time' if is_en else '用时'}: {page['time']}")
            out.append("")
            out.append(page["lead"])
            out.append("")
            for sid, sec_num, sec_title, sec_body in page["sections"]:
                prefix_n = f"{sec_num}. " if sec_num else ""
                out.append(f"#### {prefix_n}{sec_title} ({page['url']}#{sid})")
                out.append(sec_body)
                out.append("")
        (out_dir / filename).write_text("\n".join(out), encoding="utf-8")


def main() -> int:
    if len(sys.argv) != 3:
        print("Usage: build_index.py <repo_root> <out_dir>", file=sys.stderr)
        return 1
    repo_root = Path(sys.argv[1]).resolve()
    out_dir = Path(sys.argv[2]).resolve()
    site_src = repo_root / "site"

    zh_meta, zh_search, zh_pages = build_lang_data(site_src, out_dir, is_en=False)
    en_meta, en_search, en_pages = build_lang_data(site_src, out_dir, is_en=True)

    (out_dir / "nav-zh.json").write_text(
        json.dumps(zh_meta["nav"], ensure_ascii=False, separators=(",", ":")),
        encoding="utf-8",
    )
    (out_dir / "nav-en.json").write_text(
        json.dumps(en_meta["nav"], ensure_ascii=False, separators=(",", ":")),
        encoding="utf-8",
    )
    (out_dir / "search-zh.json").write_text(
        json.dumps(zh_search, ensure_ascii=False, separators=(",", ":")),
        encoding="utf-8",
    )
    (out_dir / "search-en.json").write_text(
        json.dumps(en_search, ensure_ascii=False, separators=(",", ":")),
        encoding="utf-8",
    )

    enrich_built_html(repo_root, site_src, out_dir, zh_meta, en_meta)
    write_sitemap_and_robots(repo_root, site_src, out_dir, zh_meta["nav"])
    write_llms_files(out_dir, zh_meta, en_meta, zh_pages, en_pages)

    print(
        f"index: zh={len(zh_search)} items, en={len(en_search)} items, "
        f"sitemap+robots+llms written to {out_dir}"
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
