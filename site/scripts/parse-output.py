"""Parse generated HTML and XML for check-output.mjs with the standard library."""

from html.parser import HTMLParser
import json
from pathlib import Path
import sys
from xml.etree import ElementTree


VOID = frozenset("area base br col embed hr img input link meta param source track wbr".split())
SITEMAP = "{http://www.sitemaps.org/schemas/sitemap/0.9}"
XHTML = "{http://www.w3.org/1999/xhtml}"
XLINK = "{http://www.w3.org/1999/xlink}"


class Page(HTMLParser):
    def __init__(self):
        super().__init__()
        self.stack = []
        self.elements = []
        self.scripts = []
        self.article_links = None
        self.footer = None
        self.language_links = None
        self.agent_prompt = None

    def tag(self, name, attrs):
        attrs = {key: value if value is not None else "" for key, value in attrs}
        self.elements.append((name, attrs))
        if name == "article":
            self.article_links = []
        if name == "footer":
            self.footer = []
        if name == "ul" and attrs.get("id") == "header-languages":
            self.language_links = []
        if name == "section" and "data-agent-prompt" in attrs:
            self.agent_prompt = {
                "value": attrs.get("data-agent-prompt-value", ""),
                "variant": attrs.get("data-variant", ""),
                "source": "",
                "text": "",
                "links": [],
            }
        if name == "a":
            if any("data-agent-prompt" in attrs for _, attrs in self.stack):
                self.agent_prompt["links"].append(attrs)
            if any(tag == "article" for tag, _ in self.stack):
                self.article_links.append(attrs.get("href"))
            if any(tag == "footer" for tag, _ in self.stack):
                self.footer.append(attrs.get("href"))
            if any(attrs.get("id") == "header-languages" for _, attrs in self.stack):
                self.language_links.append(attrs.get("href"))
        return attrs

    def handle_starttag(self, tag, attrs):
        attrs = self.tag(tag, attrs)
        if tag not in VOID:
            self.stack.append((tag, attrs))
        if tag == "script":
            self.scripts.append([attrs, ""])

    def handle_startendtag(self, tag, attrs):
        self.tag(tag, attrs)

    def handle_endtag(self, tag):
        for index in range(len(self.stack) - 1, -1, -1):
            if self.stack[index][0] == tag:
                del self.stack[index:]
                break

    def handle_data(self, data):
        if self.stack and self.stack[-1][0] == "script":
            self.scripts[-1][1] += data
        if any("data-agent-prompt-source" in attrs for _, attrs in self.stack):
            self.agent_prompt["source"] += data
        if any("data-agent-prompt-text" in attrs for _, attrs in self.stack):
            self.agent_prompt["text"] += data


def parse_file(path):
    if path.suffix == ".html":
        parser = Page()
        parser.feed(path.read_text(encoding="utf-8"))
        parser.close()
        return {
            "elements": parser.elements,
            "scripts": parser.scripts,
            "articleLinks": parser.article_links,
            "footerLinks": parser.footer,
            "languageLinks": parser.language_links,
            "agentPrompt": parser.agent_prompt,
        }
    root = ElementTree.parse(path).getroot()
    if root.tag == SITEMAP + "sitemapindex":
        return [entry.findtext(SITEMAP + "loc") for entry in root.findall(SITEMAP + "sitemap")]
    if path.suffix == ".xml":
        if root.tag != SITEMAP + "urlset":
            raise ValueError(f"Expected sitemap urlset in {path}")
        return [
            {
                "location": entry.findtext(SITEMAP + "loc"),
                "links": [link.attrib for link in entry.findall(XHTML + "link")],
            }
            for entry in root.findall(SITEMAP + "url")
        ]
    return [
        (
            element.tag.rsplit("}", 1)[-1].lower(),
            {name.replace(XLINK, "xlink:").lower(): value for name, value in element.attrib.items()},
        )
        for element in root.iter()
    ]


if __name__ == "__main__":
    root, *paths = sys.argv[1:]
    print(json.dumps({path: parse_file(Path(root) / path) for path in paths}))
