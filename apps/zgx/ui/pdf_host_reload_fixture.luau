-- Exercise the real workspace's retained state across ScriptHost::reload.
local ds = require("@ds")
ds.setup()
local Workspace = require("@app/screens/files/workspace")
local w = Workspace.get("pdf-host-reload", { root = "/test" }, "test")
local v = Workspace.view(w, "pdf-host-reload-view")
if v.doc:peek() == nil then
	ui.after(0, function() Workspace.open(v, "document.pdf") end)
end
return ui.text {
	id = "pdf-state",
	function(): string
		local doc = v.doc:get()
		if not doc then return "none" end
		return doc.state .. ":" .. (if doc.pdf then doc.pdf.id else "")
	end,
}
