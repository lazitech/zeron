ui.theme.strict("warn")
local ds = require("@ds")
local Links = require("@ds/links")
local Markdown = require("@ds/markdown")
ds.setup()
local preference = ui.state("personal_links_preference", "external")
Links.in_app = function(): boolean
	return preference:peek() == "zeron"
end
Links.opener = function(_: string): boolean
	return true
end
Links.panel = Links.opener
return ui.column {
	w_full = true,
	h_full = true,
	Markdown { text = "[Preview website](https://example.com/preview)" },
	Markdown { text = "[Transcript website](https://example.com/transcript)", transcript = true },
}
