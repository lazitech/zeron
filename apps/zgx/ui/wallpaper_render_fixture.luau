local ds = require("@ds")
ds.setup()
local actions = require("@app/screens/onboarding/actions") :: any
actions.apply_scheme = function() end
ui.persist("wallpaper_library_migrated", true)
local host = require("@app/screens/settings/host") :: any
local appearance = require("@app/screens/shell/appearance")
local drawn = ui.state("render_fixture_drawn", {} :: { any })
local requests = ui.state("render_fixture_requests", 0)
local done: ((any) -> ())? = nil
local failed: ((any) -> ())? = nil
local limit = 4096
host.call = function(name: string, arg: any): any
	if name == "wallpaper.render" then
		requests:add(1)
		limit = if arg.effect == "none" then 4096 else 2048
		return { after = function(_self: any, ok: (any) -> (), bad: (any) -> ()) done, failed = ok, bad end }
	end
	return { after = function(_self: any, ok: (any) -> ()) ok(nil) end }
end
local generated = ui.bitmap(8, 8, function(x: number, y: number): number return (x + y) / 14 end)
local wallpaper = require("@ds/wallpaper") :: any
local picture = wallpaper.Picture
wallpaper.Picture = function(props: any): Node
	drawn:push({ path = props.src, w = props.w, h = props.h })
	local copy = table.clone(props)
	copy.src = function() return generated end
	return picture(copy)
end
local homepage = require("@app/screens/shell/homepage_wallpaper")
ui.command { id = "render.ready", title = "Finish bounded render", run = function()
	if done then done({ path = `/cache/{limit}.png`, w = limit, h = limit / 16 * 9 }) end
end }
ui.command { id = "render.fail", title = "Fail bounded render", run = function() if failed then failed("failed") end end }
ui.command { id = "render.filtered", title = "Choose filtered effect", run = function() appearance.effect:set("dither") end }
appearance.image:set({ path = "/managed/5760-original.png", name = "Generated moon", w = 5760, h = 3240, x = 0.5, y = 0.5, zoom = 1 })
appearance.choose("image")
return ui.div { w_full = true, h_full = true, relative = true, homepage.View() }
