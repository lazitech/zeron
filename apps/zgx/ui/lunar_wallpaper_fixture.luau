-- Generate the test photograph in memory; never open a personal wallpaper.
local moon = ui.bitmap(8, 8, function(x: number, y: number): number return (x + y) / 14 end)
local wallpaper = require("@ds/wallpaper") :: any
local picture = wallpaper.Picture
wallpaper.Picture = function(props: any): Node
	if props.src == "/fixture/generated-lunar.png" then
		props = table.clone(props)
		props.src = function() return moon end
	end
	return picture(props)
end
local shell = require("@app/shell_fixture")
local appearance = require("@app/screens/shell/appearance")
appearance.image:set({ path = "/fixture/generated-lunar.png", name = "Test moon", w = 8, h = 8, x = 0.5, y = 0.5, zoom = 1 })
appearance.effect:set("none")
appearance.choose("image")
return shell
