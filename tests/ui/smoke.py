"""Browser smoke test for the UI shell.

Requires playwright (Python) with Chromium:

    pnpm --filter @lintas/desktop build
    (cd apps/desktop/dist && python3 -m http.server 4173 &)
    python3 tests/ui/smoke.py
"""
from playwright.sync_api import sync_playwright
import json, os

URL = os.environ.get("LINTAS_UI_URL", "http://127.0.0.1:4173/")
out = {"console": [], "steps": []}

def step(name, ok, detail=""):
    out["steps"].append({"step": name, "ok": bool(ok), "detail": detail})
    print(("PASS " if ok else "FAIL ") + name + (" :: " + detail if detail else ""))

with sync_playwright() as p:
    browser = p.chromium.launch(args=["--force-color-profile=srgb"])
    context = browser.new_context(
        viewport={"width": 1440, "height": 900},
        device_scale_factor=1,
        permissions=["clipboard-read", "clipboard-write"],
    )
    page = context.new_page()
    page.on("console", lambda m: out["console"].append(f"{m.type}: {m.text}"))
    page.on("pageerror", lambda e: out["console"].append(f"pageerror: {e}"))

    page.goto(URL, wait_until="networkidle")
    page.wait_for_timeout(2200)  # let the route art finish drawing
    step("lock screen renders", page.locator(".lock").is_visible())
    step("lock form focused", page.evaluate("document.activeElement && document.activeElement.id") == "master")
    page.screenshot(path="shots/01-lock.png")

    page.fill("#master", "lintas-demo-password")
    page.click("button[type=submit]")
    page.wait_for_selector(".hostsview", timeout=5000)
    step("unlock leads to hosts view", page.locator(".hostsview").is_visible())

    rows = page.locator(".brow")
    step("host rows render", rows.count() > 0, f"{rows.count()} rows")
    step("status bar shows demo badge", page.locator(".demo-badge").count() == 1)
    page.screenshot(path="shots/02-hosts.png")

    # select a row, inspector must follow
    rows.nth(2).click()
    page.wait_for_timeout(150)
    step("inspector shows selected host", page.locator(".insp h2").inner_text() != "Pilih sebuah host.",
         page.locator(".insp h2").inner_text())
    page.screenshot(path="shots/03-inspector.png")

    # route map
    page.get_by_role("button", name="Peta rute").click()
    page.wait_for_timeout(400)
    step("route map renders stations", page.locator(".stn-g").count() > 0, f"{page.locator('.stn-g').count()} stations")
    page.screenshot(path="shots/04-map.png")

    # palette
    page.keyboard.press("Control+k")
    page.wait_for_selector(".pal")
    page.keyboard.type("prod")
    page.wait_for_timeout(200)
    items = page.locator(".pitem")
    step("palette filters", items.count() > 0, f"{items.count()} items")
    step("palette first item selected", page.locator('.pitem[aria-selected="true"]').count() == 1)
    page.screenshot(path="shots/05-palette.png")

    # run first item -> plan tab
    page.keyboard.press("Enter")
    page.wait_for_selector(".view", timeout=3000)
    step("plan view opens", page.locator(".code").count() >= 1)
    step("plan shows ssh command", "ssh " in page.locator(".code").first.inner_text())
    page.screenshot(path="shots/06-plan.png")

    # host form
    page.keyboard.press("Control+k")
    page.keyboard.type("Host baru")
    page.wait_for_timeout(150)
    page.keyboard.press("Enter")
    page.wait_for_selector(".modal")
    step("host form opens", page.locator(".modal").is_visible())
    page.keyboard.press("Escape")
    page.wait_for_timeout(200)
    step("escape closes modal", page.locator(".modal").count() == 0)

    # search focus via "/"
    page.locator(".tab.home").click()
    page.wait_for_timeout(150)
    page.get_by_role("button", name="Daftar").click()
    page.wait_for_timeout(150)
    page.keyboard.press("/")
    page.wait_for_timeout(100)
    step("slash focuses search", page.evaluate("document.activeElement.id") == "host-search")
    page.keyboard.type("db")
    page.wait_for_timeout(200)
    rows_after = page.locator(".brow").count()
    step("search filters rows", 0 < rows_after < 8, f"{rows_after} of 8 rows")
    page.fill("#host-search", "")
    page.wait_for_timeout(100)
    step("clearing search restores rows", page.locator(".brow").count() == 8)

    # tag filter
    page.locator(".tag", has_text="docker").first.click()
    page.wait_for_timeout(150)
    step("tag filter narrows the list", 0 < page.locator(".brow").count() < 8, f"{page.locator('.brow').count()} rows")
    page.locator(".tag", has_text="docker").first.click()
    page.wait_for_timeout(150)

    # line filter from the sidebar
    page.locator(".side .nav", has_text="Production").first.click()
    page.wait_for_timeout(150)
    step("line filter narrows the list", page.locator(".brow").count() == 4, f"{page.locator('.brow').count()} rows")
    page.locator(".side .nav", has_text="Semua host").first.click()
    page.wait_for_timeout(150)

    # double click opens a plan tab
    tabs_before = page.locator(".tab").count()
    page.locator(".brow").first.dblclick()
    page.wait_for_timeout(300)
    step("double click opens a plan tab", page.locator(".tab").count() == tabs_before + 1,
         f"{tabs_before} -> {page.locator('.tab').count()} tabs")
    page.locator(".tab.home").click()
    page.wait_for_timeout(150)

    # keychain
    page.locator(".tab.home").click()
    page.locator(".side .nav", has_text="Keychain").first.click()
    page.wait_for_selector(".keylist", timeout=3000)
    step("keychain lists keys", page.locator(".krow").count() == 2, f"{page.locator('.krow').count()} rows")
    step("fingerprints render in mono", page.locator(".kfp").first.inner_text().startswith("SHA256:"))
    step("an in-use key cannot be deleted", page.locator('[aria-label="Hapus kunci deploy-ed25519"]').is_disabled())
    page.screenshot(path="shots/11-keychain.png")

    page.get_by_role("button", name="Buat kunci").first.click()
    page.wait_for_selector(".modal")
    page.fill("#k-label", "smoke-generated")
    page.locator(".modal .btn.pri").click()
    page.wait_for_timeout(400)
    step("generate adds a key", page.locator(".krow").count() == 3, f"{page.locator('.krow').count()} rows")
    step("modal closes after generate", page.locator(".modal").count() == 0)

    page.locator('[aria-label="Salin public key smoke-generated"]').click()
    page.wait_for_timeout(200)
    step("copy reports success", "disalin" in page.locator(".toast").last.inner_text(),
         page.locator(".toast").last.inner_text())

    page.get_by_role("button", name="Impor kunci").first.click()
    page.wait_for_selector(".modal")
    step("import form starts with an empty file label",
         "belum ada berkas" in page.locator(".modal").inner_text())
    page.locator(".modal .btn.pri").click()
    page.wait_for_timeout(200)
    step("empty import shows validation", len(page.locator('.modal [role="alert"]').inner_text()) > 0,
         page.locator('.modal [role="alert"]').inner_text())
    page.fill("#k-label", "smoke-imported")
    page.fill("#k-body", "-----BEGIN OPENSSH PRIVATE KEY-----\nAAAA\n-----END OPENSSH PRIVATE KEY-----")
    page.locator(".modal .btn.pri").click()
    page.wait_for_timeout(400)
    step("import adds a key", page.locator(".krow").count() == 4, f"{page.locator('.krow').count()} rows")
    page.screenshot(path="shots/12-keychain-more.png")

    page.locator('[aria-label="Hapus kunci smoke-imported"]').click()
    page.wait_for_timeout(300)
    step("delete removes an unused key", page.locator(".krow").count() == 3, f"{page.locator('.krow').count()} rows")

    # host form picks a key
    page.locator(".side .nav", has_text="Host").first.click()
    page.wait_for_timeout(200)
    page.locator(".vtop .btn.pri", has_text="Host").click()
    page.wait_for_selector(".modal")
    page.locator(".modal .seg button", has_text="SSH key").click()
    page.wait_for_timeout(200)
    step("key picker appears for key auth", page.locator("#f-key").count() == 1)
    options = page.locator("#f-key option").count()
    step("key picker lists the keychain", options == 4, f"{options} options")
    page.keyboard.press("Escape")
    page.wait_for_timeout(200)

    # tunnels
    page.locator(".side .nav", has_text="Tunnel").first.click()
    page.wait_for_selector(".view", timeout=3000)
    step("tunnel view opens", page.locator("h1.vtitle", has_text="Tunnel").count() == 1)
    step(
        "tunnel needs a live session",
        page.locator(".empty .serif", has_text="Belum ada sesi SSH.").count() == 1,
    )
    step("no tunnel form without a session", page.locator(".tform").count() == 0)
    page.screenshot(path="shots/13-tunnels.png")

    # settings + theme
    page.get_by_role("button", name="Pengaturan").first.click()
    page.wait_for_selector(".settings")
    page.screenshot(path="shots/07-settings.png")
    page.locator(".theme", has_text="Gruvbox").click()
    page.wait_for_timeout(150)
    theme = page.evaluate("getComputedStyle(document.documentElement).getPropertyValue('--term-bg').trim()")
    step("theme switch applies", theme == "#282828", theme)
    page.locator(".swatch", has_text="Es").click()
    page.wait_for_timeout(150)
    accent = page.evaluate("getComputedStyle(document.documentElement).getPropertyValue('--acc').trim()")
    step("accent switch applies", accent == "#5ee0ff", accent)
    page.screenshot(path="shots/08-settings-cyan.png")

    # local terminal through the session layer (demo shell in the dev bridge)
    page.locator(".side .nav", has_text="Demo shell").first.click()
    page.wait_for_selector(".termhost .xterm", timeout=5000)
    page.wait_for_timeout(800)
    page.keyboard.type("help")
    page.keyboard.press("Enter")
    page.wait_for_timeout(400)
    step(
        "file panel stays closed for a local shell",
        page.locator(".statusbar button", has_text="berkas").count() == 0,
    )
    status = page.locator(".statusbar").inner_text()
    step("local session reaches online", "online" in status, status.replace("\n", " "))
    step("terminal canvas mounted", page.locator(".termhost .xterm-screen").count() == 1)
    page.screenshot(path="shots/10-terminal.png")
    page.locator(".tab .tx").last.click()
    page.wait_for_timeout(200)

    # lock again
    page.keyboard.press("Control+Shift+L")
    page.wait_for_selector(".lock", timeout=3000)
    step("ctrl+shift+L locks vault", page.locator(".lock").is_visible())
    page.screenshot(path="shots/09-relock.png")

    # keyboard focus ring check
    page.keyboard.press("Tab")
    page.wait_for_timeout(100)
    step("tab reaches an interactive element", page.evaluate("document.activeElement.tagName") in ("BUTTON", "INPUT", "A"))

    browser.close()

errors = [c for c in out["console"] if c.startswith("error") or c.startswith("pageerror")]
out["console_errors"] = errors
print("\nconsole errors:", len(errors))
for e in errors[:10]:
    print("  ", e)
passed = sum(1 for s in out["steps"] if s["ok"])
print(f"\n{passed}/{len(out['steps'])} checks passed")
json.dump(out, open("shots/report.json", "w"), indent=2)
