-- Keep navigation to the statistics page independent of a running engine.
local stats = require("@app/screens/statistics/state")
stats.load = function() end
local actions = require("@app/screens/onboarding/actions") :: any
actions.apply_scheme = function(_mode: string) end
local data = require("@app/themes_fixture_data")
local list = table.clone(data.BUILTIN)
for _, kind in { "light", "dark" } do
	local palette = table.clone(if kind == "light" then data.BUILTIN[1] else data.BUILTIN[2])
	palette.id, palette.name, palette.entry = `lunar-graphite-{kind}`, `Lunar Graphite {kind}`, "lunar-graphite"
	table.insert(list, palette)
end
require("@ds/palettes").library():set({
	state = "ready", list = list,
	entries = { { id = "lunar-graphite", name = "Lunar Graphite", source = "builtin", variants = { "lunar-graphite-light", "lunar-graphite-dark" } } },
	chosen = {},
})
require("@app/screens/shell/appearance").scheme:set("system")
require("@app/screens/settings/about").now:set({ app_version = "", available = false, channels = true })
local shell = require("./shell_fixture")
-- Persisted preferences survive repeated mounts within a test; each case starts
-- in English and explicitly selects Chinese when it needs that locale.
require("@app/screens/language").chosen:set("en")
ui.locale:set("en")
ui.command { id = "fixture.personal_search.english", title = "Reset language", run = function()
	require("@app/screens/language").chosen:set("en")
	ui.locale:set("en")
	require("@app/screens/settings/search").query:set("")
	require("@app/screens/shell/route").settings("general")
end }
return shell
