local AttachmentPath = require("../screens/chat/attachment_paths")

test("attachment paths preserve absolute paths and resolve relative paths", function()
	for _, case in {
		{ path = "/tmp/report.md", root = "/work/atlas", expected = "/tmp/report.md" },
		{ path = "C:\\tmp\\report.md", root = "C:/work/atlas", expected = "C:\\tmp\\report.md" },
		{ path = "D:/tmp/report.md", root = "C:/work/atlas", expected = "D:/tmp/report.md" },
		{ path = "\\\\server\\share\\report.md", root = "C:/work/atlas", expected = "\\\\server\\share\\report.md" },
		{ path = "docs/relative.md", root = "/work/atlas/", expected = "/work/atlas/docs/relative.md" },
		{ path = "docs/relative.md", root = "/", expected = "/docs/relative.md" },
		{ path = "docs/relative.md", expected = "docs/relative.md" },
	} do
		expect(AttachmentPath(case.path, case.root)).to_be(case.expected)
	end
end)

for _, case in {
	{ link = "Absolute report", file = "report.md", path = "/tmp/report.md" },
	{ link = "Relative report", file = "relative.md", path = "/work/atlas/docs/relative.md" },
} do
	test(`a transcript tab for {case.link} dragged to the composer keeps its attachment path`, function()
		local app = mount("panel_context_fixture.luau")
		app:resize(1400, 900)
		app:frames(30)
		app:click('#shell-sidebar >> role:button "Fix the build"')
		app:command("context.attachment_links")
		expect(app:wait(`#transcript >> role:link "{case.link}"`, { timeout_ms = 15000 })).to_be(true)
		app:click(`#transcript >> role:link "{case.link}"`)
		expect(app:wait(`#panel-strip >> role:tab "{case.file}"`, { timeout_ms = 15000 })).to_be(true)
		app:frames(30)
		local field = '#chat-composer >> role:textbox'
		app:drag(`#panel-strip >> role:tab "{case.file}"`, field)
		app:frames(20)
		app:command("context.snapshot")
		local cargo = app:state("context.snapshot").main
		expect(#cargo).to_be(1)
		expect(cargo[1].path).to_be(case.path)
		expect(cargo[1].on_host).to_be(true)
		app:type(field, "Review this")
		app:key("Enter")
		app:frames(30)
		local sent = app:state("fixture_sent")
		expect(#sent).to_be(1)
		expect(sent[1].session).to_be("a1")
		expect(sent[1].attachments[1].path).to_be(case.path)
		expect(sent[1].attachments[1].on_host).to_be(true)
		expect(app:error()).to_be_nil()
	end)
end

test("a same-device file tab still drops into an unsent side chat", function()
	local app = mount("panel_context_fixture.luau")
	app:resize(1400, 900)
	app:frames(30)
	app:click('#shell-sidebar >> role:button "Fix the build"')
	app:command("context.file")
	app:frames(30)
	app:command("context.unsent")
	app:frames(30)
	app:drag('#panel-strip >> role:tab "notes.md"', '.side-chat-tab >> role:textbox')
	app:frames(20)
	app:command("context.snapshot")
	local cargo = app:state("context.snapshot").unsent
	expect(#cargo).to_be(1)
	expect(cargo[1].rel).to_be("notes.md")
	expect(cargo[1].on_host).to_be(true)
	expect(app:error()).to_be_nil()
end)

test("a remote lane file cannot be dropped into a chat on another device", function()
	local app = mount("panel_context_fixture.luau")
	app:resize(1400, 900)
	app:frames(30)
	app:click('#shell-sidebar >> role:button "Fix the build"')
	app:command("context.remote_file")
	app:frames(30)
	local field = '#chat-composer >> role:textbox'
	app:drag('#panel-strip >> role:tab "notes.md"', field)
	app:frames(20)
	app:command("context.snapshot")
	expect(#app:state("context.snapshot").main).to_be(0)
	expect(app:tree("role:status")).to_contain("Files can't be dragged between devices")
	expect(app:error()).to_be_nil()
end)

test("the cross-device drop notice follows Chinese locale", function()
	local app = mount("panel_context_fixture.luau")
	app:resize(1400, 900)
	app:frames(30)
	app:click('#shell-sidebar >> role:button "Fix the build"')
	app:command("context.remote_file")
	app:command("context.chinese")
	app:frames(30)
	app:drag('#panel-strip >> role:tab "notes.md"', '#chat-composer >> role:textbox')
	app:frames(20)
	expect(app:tree("role:status")).to_contain("无法跨设备拖放文件")
	expect(app:error()).to_be_nil()
end)
