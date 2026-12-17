ui.theme.strict("warn")
local ds = require("@ds")
ds.setup()
local api = require("@app/screens/files/api") :: any
local Workspace = require("@app/screens/files/workspace")
local FileViewer = require("@ds/file_viewer")
local Pdf = require("@app/screens/files/pdf")
local calls = ui.state("pdf_test_calls", "")
local renders = ui.state("pdf_test_renders", "")
local closed = ui.state("pdf_test_closed", "")
local released = ui.state("pdf_test_released", "")
local last_render_id = ui.state("pdf_test_last_render_id", "")
local opened = ui.state("pdf_test_opened", "")
local generation = ui.state("pdf_test_generation", 0)
local pdf_scale = ui.state("pdf_test_scale", 1)
api.pdf_scale = pdf_scale
local slow_first = false
local hold_renders = false
local cancels = ui.state("pdf_test_cancels", "")
local race_opens = 0
local switch_opens = 0
local function settled(value: any, err: string?): any
	return { after = function(_, ok, fail)
		ui.after(0, function() if err then fail({ message = err }) else ok(value) end end)
	end }
end
api.read = function(_, path)
	return settled({ path = path, checkout = "checkout", encoding = "binary", here = false })
end
api.pdf_open = function(target, path)
	calls:set("pdf:" .. path)
	opened:set(opened:peek() .. `;{path}@{target.root}`)
	if path == "broken.pdf" then return settled(nil, "Encrypted PDF") end
	local pages = { 0, 1.5, 3 }
	if path == "long.pdf" then
		pages = {}
		for i = 0, 100 do table.insert(pages, i * 1.5) end
	end
	slow_first = path == "slow.pdf"
	renders:set("")
	if path == "switch.pdf" then
		switch_opens += 1
		return settled({ id = `{path}:{switch_opens}`, pages = pages })
	end
	if path == "reload-race.pdf" then
		race_opens += 1
		local id = `{path}:{race_opens}`
		local delay = if race_opens == 1 then 700 else 50
		return { after = function(_, ok, _fail)
			ui.after(delay, function() ok({ id = id, pages = pages }) end)
		end }
	end
	if path == "delayed-open.pdf" then
		return { after = function(_, ok, _fail)
			ui.after(500, function() ok({ id = path, pages = pages }) end)
		end }
	end
	return settled({ id = path, pages = pages })
end
api.pdf_render = function(id, page, width, scale, request)
	last_render_id:set(id)
	if hold_renders then
		renders:set(renders:peek() .. `;{page}:{width}:{scale}`)
		return { after = function() end }
	end
	calls:set(calls:peek() .. ",render:" .. tostring(page))
	renders:set(renders:peek() .. `;{page}:{width}:{scale}`)
	if id == "render-error.pdf" then return settled(nil, "The PDF renderer stopped unexpectedly.") end
	if slow_first and page == 0 then
		slow_first = false
		return { after = function(_, _ok, fail)
			ui.after(800, function() fail({ message = "stale render failure" }) end)
		end }
	end
	return settled({ src = "assets/favicons/zgx.png" })
end
api.pdf_close = function(id) closed:set(closed:peek() .. ";" .. id) end
api.pdf_cancel = function(id, request) cancels:set(cancels:peek() .. `;{id}#{request}`) end
ui.command { id = "hold_renders", title = "hold_renders", run = function() hold_renders = true end }
api.pdf_release = function(id) released:set(released:peek() .. ";" .. id) end
api.image = function(_, path)
	calls:set("image:" .. path)
	return settled({ src = "assets/favicons/zgx.png" })
end
api.list = function()
	return settled({ checkout = "new-checkout", can_move = true, can_delete = true, here = true, entries = {} })
end
local w = Workspace.get("pdf-test", { root = "/test" }, "test")
local v = Workspace.view(w, "pdf-test")
for _, path in { "document.pdf", "second.pdf", "switch.pdf", "long.pdf", "slow.pdf", "delayed-open.pdf", "reload-race.pdf", "broken.pdf", "render-error.pdf", "picture.png" } do
	ui.command { id = path, title = path, run = function() Workspace.open(v, path) end }
end
ui.command { id = "remove_pdf", title = "remove_pdf", run = function()
	local d = v.doc:peek()
	if d then
		Workspace.apply(w, { n = 1, key = w.key, resync = false, changes = { { kind = "removed", path = d.path } } }, true)
	end
end }
ui.command { id = "rename_pdf", title = "rename_pdf", run = function()
	local d = v.doc:peek()
	if d then
		Workspace.apply(w, { n = 1, key = w.key, resync = false, changes = { { kind = "renamed", path = "second.pdf", old_path = d.path } } }, true)
		-- The real files pane opens the active path in its effect.
		Workspace.open(v, v.active:peek())
	end
end }
ui.command { id = "discard_pdf", title = "discard_pdf", run = function()
	local d = v.doc:peek()
	if d then Workspace.discard(v, d.path) end
end }
ui.command { id = "reload_pdf", title = "reload_pdf", run = function()
	last_render_id:set("")
	Workspace.forget()
	w = Workspace.get("pdf-test", { root = "/test" }, "test")
	v = Workspace.view(w, "pdf-test")
	generation:set(generation:peek() + 1)
end }
ui.command { id = "switch_workspace_pdf", title = "switch_workspace_pdf", run = function()
	last_render_id:set("")
	w = Workspace.get("pdf-other", { root = "/other" }, "other")
	v = Workspace.view(w, "pdf-test")
	generation:set(generation:peek() + 1)
end }
ui.command { id = "switch_checkout_pdf", title = "switch_checkout_pdf", run = function()
	last_render_id:set("")
	w.checkout = "old-checkout"
	Workspace.load(w, "")
end }
ui.command { id = "reload_new_generation_pdf", title = "reload_new_generation_pdf", run = function()
	last_render_id:set("")
	api.pdf_generation += 1
	Workspace.forget()
	w = Workspace.get("pdf-test", { root = "/test" }, "test")
	v = Workspace.view(w, "pdf-test")
	generation:set(generation:peek() + 1)
end }
ui.command { id = "zoom_pdf", title = "zoom_pdf", run = function()
	ui.window.zoom:set(1.5)
	pdf_scale:set(2)
end }
return ui.presence(generation, function(): Node
	return FileViewer { id = "file-viewer", w_full = true, h_full = true, doc = v.doc,
		pdf_view = function(pdf) return Pdf { pdf = pdf } end }
end, { w_full = true, h_full = true })
