local function check_image(path: string, full: string)
	local app = mount("panel_fixture.luau")
	app:resize(1200, 800)
	app:frames(10)
	app:set_state("test_open_path", path)
	app:command("test.open_file")
	expect(app:wait('#file-viewer >> "photo.png"', { timeout_ms = 15000 })).to_be(true)
	app:frames(20)
	app:command("test.inspect_file")
	local doc = app:state("test_panel_file_doc")
	expect(doc.image).to_be(full)
	expect(doc.absolute).to_be(full)
	expect(app:has('#file-viewer >> role:img "photo.png"')).to_be(true)
	if app:has('#file-viewer >> role:button "Copy Path"') then
		app:click('#file-viewer >> role:button "Copy Path"')
	else
		app:click('#file-viewer >> role:button "More"')
		expect(app:wait('role:menuitem "Copy Path"', { timeout_ms = 5000 })).to_be(true)
		app:click('role:menuitem "Copy Path"')
	end
	expect(app:clipboard()).to_be(full)
	expect(app:error()).to_be(nil)
end

test("an absolute image opened from a session keeps its preview and copied path", function()
	check_image("/tmp/photo.png", "/tmp/photo.png")
end)

test("a relative image opened from a session resolves against its root", function()
	check_image("src/photo.png", "/proj/src/photo.png")
end)
