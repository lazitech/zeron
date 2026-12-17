-- A session's files, as the host reaches them (src/files.rs): its folders listed one at a time, its files read, saved, made, moved and deleted, and what changes o

local M = {}
-- A fresh VM cannot hear an older VM's async completions. Invalidate its
-- host-owned sessions before any view recovers retained document state.
local pdf_host, generation = pcall(function() return ui.call_sync("files.pdf_release_all") end)
M.pdf_generation = if pdf_host and type(generation) == "number" then generation else 0

export type Target = { chat: string?, space: string?, device: string?, root: string? }

export type Entry = {
	name: string,
	path: string,
	dir: boolean,
	kind: string,
	size: number?,
	ignored: boolean,
	readonly: boolean,
	rev: string?,
}
export type Listing = { checkout: string?, can_move: boolean, can_delete: boolean, here: boolean?, truncated: boolean, entries: { Entry } }

export type File = {
	checkout: string?,
	path: string,
	text: string?,
	hash: string?,
	size: number?,
	encoding: string?,
	line_ending: string?,
	readonly: string?,
	truncated: boolean?,
	here: boolean?,
}

export type Change = { kind: string, path: string, old_path: string? }
export type Frame = { n: number, key: string, sequence: number?, resync: boolean, changes: { Change } }
export type Events = { [string]: number }

M.pdf_scale = ui.shared("files.pdf_scale", 1)
M.events = ui.shared("files.events", {} :: Events)
M.git = ui.shared("files.git", {} :: { [string]: { [string]: string } })

function M.frames(key: string, since: number): { Frame }
	return ui.call_sync("files.frames", { key = key, since = since }) or {}
end

function M.search_content(target: Target, query: string, opts: { limit: number?, per_file: number? }?): any
	return ui.call("files.search_content", {
		target = target,
		query = query,
		limit = opts and opts.limit,
		per_file = opts and opts.per_file,
	})
end

function M.list(target: Target, dir: string): any
	return ui.call("files.list", { target = target, dir = dir })
end

function M.read(target: Target, path: string): any
	return ui.call("files.read", { target = target, path = path })
end

export type Write = { path: string, text: string, hash: string, checkout: string, encoding: string?, line_ending: string? }
function M.write(target: Target, request: Write): any
	local arg: { [string]: any } = table.clone(request :: any)
	arg.target = target
	return ui.call("files.write", arg)
end

export type Move = { from: string, to: string, rev: string, kind: string, checkout: string }
function M.move(target: Target, request: Move): any
	local arg: { [string]: any } = table.clone(request :: any)
	arg.target = target
	return ui.call("files.move", arg)
end

export type Delete = { path: string, rev: string, kind: string, checkout: string, recursive: boolean? }
function M.delete(target: Target, request: Delete): any
	local arg: { [string]: any } = table.clone(request :: any)
	arg.target = target
	return ui.call("files.delete", arg)
end

function M.search(target: Target, query: string): any
	return ui.call("files.search", { target = target, query = query })
end

function M.create(target: Target, path: string, dir: boolean, checkout: string): any
	return ui.call("files.create", { target = target, path = path, dir = dir, checkout = checkout })
end

function M.image(target: Target, path: string, checkout: string): any
	return ui.call("files.image", { target = target, path = path, checkout = checkout })
end

function M.pdf_open(target: Target, path: string, checkout: string, view: string): any
	return ui.call("files.pdf_open", { target = target, path = path, checkout = checkout, view = view, generation = M.pdf_generation })
end

function M.pdf_release(view: string)
	if pdf_host then
		ui.call_sync("files.pdf_release", { view = view, generation = M.pdf_generation })
	end
end

function M.pdf_render(id: string, page: number, width: number, scale: number, request: string?): any
	return ui.call("files.pdf_render", { id = id, page = page, width = width, scale = scale, request = request })
end

-- A page that leaves the view gives up its queued render.
function M.pdf_cancel(id: string, request: string)
	ui.invoke("files.pdf_cancel", { id = id, request = request })
end

function M.pdf_close(id: string)
	ui.invoke("files.pdf_close", id)
end

function M.reveal(target: Target, path: string): any
	return ui.call("files.reveal", { target = target, path = path })
end

function M.open_external(target: Target, path: string): any
	return ui.call("files.open_external", { target = target, path = path })
end

function M.watch(key: string, target: Target): any
	return ui.call("files.watch", { key = key, target = target })
end

function M.unwatch(key: string)
	ui.invoke("files.unwatch", key)
end

return M
