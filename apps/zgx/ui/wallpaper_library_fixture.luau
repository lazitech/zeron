ui.theme.strict("warn")
local ds = require("@ds")
ds.setup()
local actions = require("@app/screens/onboarding/actions") :: any
actions.apply_scheme = function() end
local generated = ui.bitmap(8, 8, function(x: number, y: number): number return if (x + y) % 2 == 0 then 1 else 0.5 end)
local host = require("@app/screens/settings/host") :: any
local calls = ui.state("library_fixture_calls", {} :: { string })
local supplied = ui.state("library_fixture_entries", {
	{ path = "/test/one.png", thumbnail = "library-test.png", title = "First moon", credit = "NASA", source_url = "https://example.test/one", w = 8, h = 8 },
	{ path = "/test/two.png", thumbnail = "library-test.png", title = "Second moon", w = 8, h = 8 },
} :: { any })
local scan_mode = ui.state("library_fixture_scan_mode", "ok")
local keep_mode = ui.state("library_fixture_keep_mode", "ok")
local pending_failure: ((any) -> ())? = nil
local pending_keep: (() -> ())? = nil
ui.command { id = "library_fixture.fail_scan", title = "Fail scan", run = function()
	if pending_failure then pending_failure({ message = "failed" }) end
end }
local function failed(): any
	return { after = function(_self: any, _ok: any, bad: (any) -> ()) bad({ message = "invalid" }) end }
end
local function result(value: any): any
	return { after = function(_self: any, ok: (any) -> ()) ok(value) end }
end
host.call = function(name: string, arg: any): any
	calls:push(name)
	if name == "wallpaper.library" then
		if scan_mode:peek() == "pending" then
			return { after = function(_self: any, _ok: any, bad: (any) -> ()) pending_failure = bad end }
		end
		local entries = {}
		for _, entry in supplied:peek() do
			local copy = table.clone(entry)
			copy.thumbnail = generated
			table.insert(entries, copy)
		end
		return result({ folder = "/test", entries = entries })
	end
	if name == "wallpaper.keep" and keep_mode:peek() == "fail" then return failed() end
	if name == "wallpaper.keep" and keep_mode:peek() == "pending" then
		return { after = function(_self: any, done: (any) -> ())
			pending_keep = function() done({ path = `/managed/{string.match(arg.path, "[^/]+$")}`, name = "moon", w = 8, h = 8 }) end
		end }
	end
	if name == "wallpaper.keep" then return result({ path = `/managed/{string.match(arg.path, "[^/]+$")}`, name = "moon", w = 8, h = 8 }) end
	return result(nil)
end
host.invoke = function(name: string, arg: any?) calls:push(if arg and arg.path then `{name}:{arg.path}` else name) end
host.open_files = function(): any return result({ { path = "/test/replacement.png" } }) end
local appearance = require("@app/screens/shell/appearance")
local wallpaper = require("@app/screens/settings/wallpaper")
ui.command { id = "library_fixture.finish_keep", title = "Finish import", run = function() if pending_keep then pending_keep() end end }
ui.command { id = "library_fixture.none", title = "Choose none", run = function() appearance.choose("none") end }
ui.command { id = "library_fixture.plugin", title = "Choose plugin", run = function() appearance.use_plugin("fixture-plugin", true) end }
ui.command { id = "library_fixture.remove", title = "Remove image", run = wallpaper.remove }
ui.command { id = "library_fixture.replace", title = "Replace image", run = wallpaper.choose }
return require("@app/screens/settings/wallpaper_library").view()
