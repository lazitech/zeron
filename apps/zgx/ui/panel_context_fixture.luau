require("@app/files_stub")
local shell = require("@app/shell_fixture")
local Panel = require("@app/screens/panel")
local lanes = require("@app/screens/chat/lanes")
local shared = require("@app/screens/chat/shared")
local state = require("@app/screens/panel/state")

ui.command { id = "context.chinese", title = "Use Chinese", run = function()
	ui.locale:set("zh-Hans")
end }
ui.command { id = "context.file", title = "Open context file", run = function()
	Panel.open_file("a1", "notes.md")
end }
ui.command { id = "context.remote_file", title = "Open a remote lane file", run = function()
	Panel.open_file("a1", "notes.md", nil, nil, { id = "remote-side", device = "box", cwd = "/remote/worktree" })
end }
ui.command { id = "context.attachment_links", title = "Transcript file attachment links", run = function()
	ui.shared("fixture.chats", {} :: any):set_key("a1", {
		session = { id = "a1", state = "ready", cwd = "/work/atlas", device = "mac" },
		messages = { {
			id = "attachment-links", role = "assistant",
			text = "[Absolute report](/tmp/report.md) and [Relative report](docs/relative.md)",
		} },
	})
end }
ui.command { id = "context.side", title = "Open source side chat", run = function()
	lanes.open("a1", { kind = "side_chat", id = "s1", title = "Look into the flake" })
end }
ui.command { id = "context.other", title = "Open destination side chat", run = function()
	lanes.open("a1", { kind = "side_chat", id = "s2", title = "Write the changelog" })
end }
ui.command { id = "context.unsent", title = "Open unsent side chat", run = function()
	lanes.new_side_chat("a1")
end }
ui.command { id = "context.pick", title = "Pick another file in the existing tab", run = function()
	local Files = require("@app/screens/files")
	for _, tab in state.of("chat:a1").tabs do
		if tab.kind == "files" then
			Files.show_in_tab(tab.id, "long.txt")
		end
	end
end }
local snapshot = ui.state("context.snapshot", {} :: any)
ui.command { id = "context.snapshot", title = "Read context drafts and tabs", run = function()
	local unsent = {}
	for id in lanes.unsent:peek() do
		for _, item in shared.peek_cargo(id) do table.insert(unsent, item) end
	end
	snapshot:set({
		main = shared.peek_cargo("a1"),
		unsent = unsent,
		side = shared.peek_cargo("s2"),
		source = shared.peek_cargo("s1"),
		tabs = state.of("chat:a1"),
	})
end }

return shell
