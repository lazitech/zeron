local ds = require("@ds")
ds.setup()
local actions = require("@app/screens/onboarding/actions") :: any
actions.apply_scheme = function() end
ui.persist("wallpaper_library_migrated", true)
local host = require("@app/screens/settings/host") :: any
local appearance = require("@app/screens/shell/appearance")
local route = require("@app/screens/shell/route")
local earth = require("@app/screens/shell/ascii_earth") :: any
local mode = ui.state("earth_fixture_mode", "ready")
local focused = ui.state("earth_fixture_focused", true)
local requests = ui.state("earth_fixture_requests", {} :: { any })
local next_ms = ui.state("earth_fixture_next_ms", 10800000)
local refreshes = ui.state("earth_fixture_refreshes", 0)
local paused = ui.state("earth_fixture_paused", 0)
local finish: ((any) -> ())? = nil
host.invoke = function(name: string) if name == "ascii_earth.pause" then paused:add(1) end end
host.call = function(name: string, arg: any): any
	if name == "ascii_earth.frame" then requests:push(arg) end
	if name == "ascii_earth.refresh" then refreshes:add(1); next_ms:set(10800000) end
	return { after = function(_self: any, done: (any) -> ())
		if name == "ascii_earth.frame" and mode:peek() == "pending" then finish = done; return end
		if name == "ascii_earth.frame" and mode:peek() == "busy" then done(nil); return end
		done({ src = "", retrievedAt = "2026-11-02T20:28:14Z", bundled = true, nextRefreshMs = next_ms:peek() })
	end }
end
-- Headless focus injection; production reads ui.window.active.
earth.active = function(): boolean return earth.shown() and focused:get() end
local photo = ui.bitmap(8, 8, function(x: number, y: number): number return (x + y) / 14 end)
local wallpaper = require("@ds/wallpaper") :: any
local Picture = wallpaper.Picture
wallpaper.Picture = function(p: any): Node
	local copy = table.clone(p)
	copy.src = function() return photo end
	return Picture(copy)
end
local preview = require("@app/screens/settings/wallpaper_preview") :: any
preview.current = function(): any return appearance.image:get() end
local showing = ui.state("earth_fixture_showing", "none")
ui.effect(function() showing:set(appearance.showing:get()) end)
if not appearance.image:peek() then
	appearance.image:set({ path = "/fixture/moon", name = "Moon", w = 8, h = 8, x = 0.2, y = 0.7, zoom = 2 })
	appearance.effect:set("scanlines")
	appearance.choose("image")
end
ui.command { id = "earth.on", title = "Enable Earth", run = function() appearance.use_earth(true) end }
ui.command { id = "earth.off", title = "Disable Earth", run = function() appearance.use_earth(false) end }
ui.command { id = "earth.photo", title = "Choose wallpaper", run = function() appearance.choose("image") end }
ui.command { id = "earth.settings", title = "Show settings", run = function() route.settings("appearance") end }
ui.command { id = "earth.home", title = "Show home", run = function() route.new_chat() end }
ui.command { id = "earth.session", title = "Open session", run = function() route.open_session("fixture") end }
ui.command { id = "earth.finish", title = "Complete pending frame", run = function()
	if finish then finish({ src = "host:stale", retrievedAt = "stale", nextRefreshMs = 10800000 }) end
end }
return ui.div {
	w_full = true, h_full = true, relative = true,
	require("@app/screens/shell/homepage_wallpaper").View(),
	earth.View({}),
	require("@app/screens/settings/ascii_earth").Rows(),
}
