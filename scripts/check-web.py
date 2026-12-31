#!/usr/bin/env python3
"""Optional offline browser smoke check. Requires Playwright and its Chromium headless shell."""
from pathlib import Path
from playwright.sync_api import sync_playwright
import sys
import os

with sync_playwright() as api:
    browser = api.chromium.launch(executable_path=os.getenv("CHROMIUM"))
    for width in (360, 1024):
        p = browser.new_page(viewport={"width": width, "height": 930}, offline=True)
        errors = []
        p.on("pageerror", lambda error: errors.append(str(error)))
        p.goto((Path(__file__).resolve().parents[1] / "Spanvisor.html").as_uri())
        p.wait_for_function("document.getElementById('state').textContent === 'Rust / WASM'", timeout=6000)
        assert p.evaluate("wasm.spanvisor_contract_probe()") == 1
        def content(selector):
            return p.locator(selector).inner_text()
        assert content("#charset") == "windows-1251", content("#charset")
        assert content("#kind") == "image/bmp"
        assert content("#size") == "96 × 64"
        assert content("#ends") == "Check required"
        assert p.evaluate("document.documentElement.scrollWidth <= innerWidth")
        if len(sys.argv)>1:
            p.screenshot(path=str(Path(sys.argv[1])/f"demo-{width}.png"),full_page=True)
        p.locator('[data-end="576"]').click()
        assert content("#stored").startswith("64 ")
        assert content("#charset").startswith("Need")
        p.locator('[data-mode="1"]').click()
        assert content("#ends") == "Matched"
        assert content("#stored").startswith("333 ")
        assert content("#given").startswith("365 ")
        p.select_option("#cap", "32")
        assert content("#size") == "Buffer limit"
        p.locator('[data-mode="2"]').click()
        assert content("#given") == "0 B"
        assert content("#kind") == "Withheld"
        p.locator('[data-end="576"]').click()
        p.locator("#slider").press("Home")
        assert content("#stored").startswith("0 ")
        assert not errors, errors
        print(f"Offline Chromium {browser.version} width {width} OK")
        p.close()
    browser.close()
