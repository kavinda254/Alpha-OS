"""Render CommonMark as GTK text spans without loading HTML or remote resources."""
from markdown_it import MarkdownIt

PARSER = MarkdownIt("commonmark", {"html": False})
MAX_PREVIEW_CHARS = 256 * 1024


def render(text):
    if len(text) > MAX_PREVIEW_CHARS:
        return [("Preview is available for Markdown documents up to 262,144 characters.", ())]
    spans = []
    styles = []
    lists = []

    def emit(text, *tags):
        if not text:
            return
        formatting = tuple(dict.fromkeys([*styles, *tags]))
        spans.append((text, formatting))

    def tokens(items):
        for token in items:
            kind = token.type
            if kind == "inline":
                tokens(token.children)
            elif kind == "text":
                emit(token.content)
            elif kind in ("softbreak", "hardbreak"):
                emit("\n")
            elif kind == "image":
                alt = token.content.strip()
                emit(f"[Image: {alt}]" if alt else "[Image]", "muted")
            elif kind == "code_inline":
                emit(token.content, "code")
            elif kind in ("code_block", "fence"):
                emit(token.content.rstrip("\n"), "code")
                emit("\n\n")
            elif kind == "hr":
                emit("────────────────\n\n", "muted")
            elif kind == "heading_open":
                styles.append("heading" if token.tag in ("h1", "h2") else "subheading")
            elif kind == "heading_close":
                styles.pop()
                emit("\n\n")
            elif kind in ("blockquote_open", "em_open", "strong_open", "link_open"):
                styles.append(kind.split("_")[0])
            elif kind in ("blockquote_close", "em_close", "strong_close", "link_close"):
                styles.pop()
            elif kind == "paragraph_close":
                emit("\n" if token.hidden else "\n\n")
            elif kind in ("ordered_list_open", "bullet_list_open"):
                lists.append(int(token.attrGet("start") or 1) if kind == "ordered_list_open" else None)
            elif kind in ("ordered_list_close", "bullet_list_close"):
                lists.pop()
                if not lists:
                    emit("\n")
            elif kind == "list_item_open":
                number = lists[-1]
                mark = "•" if number is None else f"{number}."
                emit(f"{'  ' * (len(lists) - 1)}{mark} ")
                if number is not None:
                    lists[-1] += 1

    tokens(PARSER.parse(text))
    return spans
