-- The test supplies a generated raster as the host's bounded preview asset.
local drawn = ui.state("appearance_wallpaper_drawn", {} :: { string })
local artwork = require("@ds/wallpaper") :: any
local picture = artwork.Picture
artwork.Picture = function(props: any): Node
	drawn:push(props.src)
	local copy = table.clone(props)
	return picture(copy)
end
local shell = require("@app/shell_fixture")
local host = require("@app/screens/settings/host") :: any
local call = host.call
local mode = ui.state("appearance_wallpaper_mode", "ready")
local requests = ui.state("appearance_wallpaper_requests", 0)
local asset = ui.state("appearance_wallpaper_asset", "")
host.call = function(name: string, arg: any): any
	if name ~= "wallpaper.render" then return call(name, arg) end
	requests:add(1)
	local response: any = if mode:peek() == "missing" then { readable = false }
		elseif mode:peek() == "decode_failed" then { readable = true, error = "invalid" }
		else { readable = true, path = asset:peek(), w = 4096, h = 2304 }
	return { after = function(_self: any, done: (any) -> ()) done(response) end }
end
local appearance = require("@app/screens/shell/appearance")
local preview = require("@app/screens/settings/wallpaper_preview")
local current = ui.state("appearance_wallpaper_preview", nil :: any)
ui.effect(function() current:set(preview.current()) end)
ui.command { id = "appearance_wallpaper.asset", title = "Provide generated preview", run = function()
	ui.open_files({}):after(function(files: { File })
		local file = files[1]
		if file then
			-- Generated one-pixel PNG, written through the test's picked-file grant.
			ui.write_file(file, { base64 = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAIAAACQd1PeAAAADElEQVR4nGNwD44HAAHeAPoPS9nWAAAAAElFTkSuQmCC" }):after(function() asset:set(file.path) end)
		end
	end)
end }
ui.command { id = "appearance_wallpaper.large", title = "Choose generated large JPEG", run = function()
	appearance.image:set({ path = `/managed/{mode:peek()}-5760.jpg`, name = "Large moon.jpg", w = 5760, h = 3240, x = 0.5, y = 0.5, zoom = 1 })
	appearance.choose("image")
	require("@app/screens/shell/route").settings("appearance")
end }
return ui.div {
	w_full = true, h_full = true,
	shell,
	ui.presence(function(): string return if asset:get() ~= "" then "ready" else "loading" end, function(kind: string): Node
		return if kind == "ready" then ui.div { id = "appearance-fixture-ready", absolute = true, w = 0, h = 0 } else ui.div {}
	end),
}
