local ds = require("@ds")
ds.setup()
local actions = require("@app/screens/onboarding/actions") :: any
actions.apply_scheme = function() end
local full_glass = ui.state("titlebar_fixture_full_glass", true)
return ui.div {
	w_full = true, h_full = true, relative = true,
	require("@app/screens/shell/title_bar") {
		collapsed = ui.state("titlebar_fixture_collapsed", false),
		files = ui.state("titlebar_fixture_files", false),
		art = function(): boolean return true end,
		full_glass = function(): boolean return full_glass:get() end,
		panel_on_home = true,
	},
}
