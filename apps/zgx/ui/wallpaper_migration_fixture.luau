local ds = require("@ds")
ds.setup()
local actions = require("@app/screens/onboarding/actions") :: any
actions.apply_scheme = function() end
local host = require("@app/screens/settings/host") :: any
local appearance = require("@app/screens/shell/appearance")
local requests = ui.state("legacy_fixture_requests", 0)
local forgotten = ui.state("legacy_fixture_forgotten", "")
local answer: ((any) -> ())? = nil
local reject: ((any) -> ())? = nil
local picker_reply: ((any) -> ())? = nil
host.call = function(name: string, arg: any?): any
	if name ~= "wallpaper.legacy" then
		return { after = function(_self: any, done: (any) -> ())
			done(if name == "wallpaper.render" then { readable = true, path = arg.path, w = 8, h = 4 } else nil)
		end }
	end
	requests:add(1)
	return { after = function(_self: any, ok: (any) -> (), bad: (any) -> ()) answer, reject = ok, bad end }
end
host.invoke = function(_name: string, arg: any) forgotten:set(arg.path) end
host.open_files = function(): any
	return { after = function(_self: any, done: (any) -> ()) picker_reply = done end }
end
local wallpaper = require("@app/screens/settings/wallpaper")
local migration = require("@app/screens/settings/wallpaper_migration")
ui.command { id = "legacy.start", title = "Start migration", run = migration.start }
ui.command { id = "legacy.earth", title = "Enable Earth during migration", run = function() appearance.use_earth(true) end }
ui.command { id = "legacy.none", title = "Choose none", run = function() appearance.choose("none") end }
ui.command { id = "legacy.pick", title = "Open image picker", run = wallpaper.choose }
ui.command { id = "legacy.cancel_picker", title = "Cancel image picker", run = function()
	if picker_reply then picker_reply({}) end
end }
ui.command { id = "legacy.error", title = "Fail migration", run = function() if reject then reject("failed") end end }
ui.command { id = "legacy.deliver", title = "Deliver migration", run = function()
	if answer then answer({ path = "/managed/legacy.png", name = "Moon", source = "/test/moon.png", folder = "/test", w = 8, h = 4, effect = "none", x = 0.2, y = 0.7, zoom = 2 }) end
end }
migration.start()
return ui.column { ds.Text { "Wallpaper migration fixture" } }
