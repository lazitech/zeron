local ds = require("@ds")
ds.setup()
local actions = require("@app/screens/onboarding/actions") :: any
actions.apply_scheme = function() end
local host = require("@app/screens/settings/host") :: any
local scans = ui.state("migration_race_scans", {} :: { string })
local legacy_reply: ((any) -> ())? = nil
local replies: { [string]: (any) -> () } = {}

host.call = function(name: string, arg: any): any
	if name == "wallpaper.legacy" then
		return { after = function(_self: any, done: (any) -> ()) legacy_reply = done end }
	end
	if name == "wallpaper.library" then
		local folder = arg.folder
		scans:push(folder)
		return { after = function(_self: any, done: (any) -> ()) replies[folder] = done end }
	end
	return { after = function() end }
end
host.invoke = function() end

local library = require("@app/screens/settings/wallpaper_library")
local migration = require("@app/screens/settings/wallpaper_migration")
ui.command { id = "race.scan", title = "Start scan", run = library.refresh }
ui.command { id = "race.legacy", title = "Finish legacy", run = function()
	if legacy_reply then legacy_reply({ path = "/managed/legacy.png", name = "Moon", source = "/legacy/moon.png", folder = "/legacy", w = 8, h = 4, effect = "none", x = 0.5, y = 0.5, zoom = 1 }) end
end }
ui.command { id = "race.default", title = "Finish default scan", run = function()
	local reply = replies[""]
	if reply then reply({ folder = "/default", entries = { { path = "/default/default.png", title = "Default" } } }) end
end }
ui.command { id = "race.migrated", title = "Finish migrated scan", run = function()
	local reply = replies["/legacy"]
	if reply then reply({ folder = "/legacy", entries = { { path = "/legacy/moon.png", title = "Moon" } } }) end
end }
ui.command { id = "race.choose_folder", title = "Choose another folder", run = function()
	library.set_folder("/chosen")
end }
migration.start()
return ui.div {}
