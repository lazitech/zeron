-- Files retain their chat/device context, including absolute read-only files.
local ds = require("@ds")
local FileLinks = require("@app/screens/chat/file_links")
local files = require("@app/screens/files/api")
local route = require("@app/screens/shell/route")
local boundary = require("@app/screens/shell/boundary")

return function(which: () -> string?, session: () -> any, before_file: (() -> ())?, lane_file: boolean?): (string, boolean?) -> ()
	return function(target: string, ctrl: boolean?)
		local chat = string.match(target, "^zeron%-chat:([%w%-_]+)$")
		if chat then
			route.open_session(chat)
			return
		end
		local s = session()
		local r = FileLinks.resolve(target, if s then s.cwd else nil)
		local id = which()
		if not r or not id or (lane_file and not s) then
			return
		end
		if (s and s.id and string.sub(s.id, 1, 11) == "codex-flow:") or string.sub(id, 1, 11) == "codex-flow:" then
			return
		end
		-- The engine resolves relative paths in the parent chat's checkout.
		-- Worker links instead belong to the card worktree carried by its host.
		local path = r.path
		if s and s.absolute_paths and s.cwd and string.sub(path, 1, 1) ~= "/" then
			path = string.gsub(s.cwd, "/+$", "") .. "/" .. path
		end
		if ctrl then
			if s then
				files.open_external({ chat = s.id or id, device = s.device, root = s.cwd }, path):after(function() end, function()
					ds.toast.show { title = ui.t("files.workspace.not_opened", { name = string.match(r.path, "([^/]+)$") or r.path }), tone = "danger" }
				end)
			end
			return
		end
		if before_file then
			before_file()
		end
		local panel: any = boundary.load("@app/screens/panel")
		if panel and panel.open_file then
			local file_session = if lane_file and s then { id = s.id or id, device = s.device, cwd = s.cwd } else nil
			(panel.open_file :: any)(id, path, route.project:peek(), { line = r.line, column = r.column, end_line = r.end_line }, file_session)
		end
	end
end
