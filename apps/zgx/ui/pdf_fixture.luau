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
local last_render_id = ui.state("pdf_test_last_render_id", "")
local generation = ui.state("pdf_test_generation", 0)
local pdf_scale = ui.state("pdf_test_scale", 1)
api.pdf_scale = pdf_scale
local slow_first = false
local race_opens = 0
local function settled(value: any, err: string?): any
	return { after = function(_, ok, fail)
		ui.after(0, function() if err then fail({ message = err }) else ok(value) end end)
	end }
end
api.read = function(_, path)
	return settled({ path = path, checkout = "checkout", encoding = "binary", here = false })
end
api.pdf_open = function(_, path)
	calls:set("pdf:" .. path)
	if path == "broken.pdf" then return settled(nil, "Encrypted PDF") end
	local pages = { 0, 1.5, 3 }
	if path == "long.pdf" then
		pages = {}
		for i = 0, 100 do table.insert(pages, i * 1.5) end
	end
	slow_first = path == "slow.pdf"
	renders:set("")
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
api.pdf_render = function(id, page, width, scale)
	last_render_id:set(id)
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
api.image = function(_, path)
	calls:set("image:" .. path)
	return settled({ src = "assets/favicons/zgx.png" })
end
local w = Workspace.get("pdf-test", { root = "/test" }, "test")
local v = Workspace.view(w, "pdf-test")
for _, path in { "document.pdf", "second.pdf", "long.pdf", "slow.pdf", "delayed-open.pdf", "reload-race.pdf", "broken.pdf", "render-error.pdf", "picture.png" } do
	ui.command { id = path, title = path, run = function() Workspace.open(v, path) end }
end
ui.command { id = "reload_pdf", title = "reload_pdf", run = function()
	last_render_id:set("")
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
