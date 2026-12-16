local function gallery(): any
	local app = mount("wallpaper_library_fixture.luau")
	app:resize(800, 600)
	app:frames(10)
	return app
end

local function button_node(app: any, title: string): string
	for line in app:tree():gmatch("[^\n]+") do
		if line:find(`button "Choose {title}"`, 1, true) then return line:match("@(%d+)") or "" end
	end
	return ""
end

test("Wallpaper library: lists images, marks the active choice and applies another", function()
	local app = gallery()
	expect(app:has('role:button "Choose First moon"')).to_be(true)
	expect(app:has('role:button "Choose Second moon"')).to_be(true)
	expect(app:has('"NASA"')).to_be(true)
	expect(app:count("#wallpaper-library-selected")).to_be(0)
	app:click('role:button "Choose First moon"')
	app:frames(5)
	expect(app:state("shell_wallpaper")).to_be("image")
	expect(app:state("shell_wallpaper_image").source).to_be("/test/one.png")
	expect(app:count("#wallpaper-library-selected")).to_be(1)
	app:click('role:button "Choose Second moon"')
	app:frames(5)
	expect(app:state("shell_wallpaper_image").source).to_be("/test/two.png")
	expect(app:count("#wallpaper-library-selected")).to_be(1)
	expect(app:error()).to_be_nil()
end)

test("Wallpaper library: None during import invalidates the pending selection", function()
	local app = gallery()
	app:set_state("library_fixture_keep_mode", "pending")
	app:click('role:button "Choose First moon"')
	app:command("library_fixture.none")
	app:command("library_fixture.finish_keep")
	app:frames(2)
	expect(app:state("shell_wallpaper")).to_be("none")
	expect(app:state("shell_wallpaper_image")).to_be(nil)
	expect(app:state("library_fixture_calls")).to_contain("wallpaper.forget:/managed/one.png")
	expect(app:error()).to_be_nil()
end)

test("Wallpaper library: plugin, remove and picker choices invalidate gallery imports", function()
	for _, control in { "plugin", "remove", "replace" } do
		local app = gallery()
		app:click('role:button "Choose First moon"')
		app:set_state("library_fixture_keep_mode", "pending")
		app:click('role:button "Choose Second moon"')
		app:set_state("library_fixture_keep_mode", "ok")
		app:command(`library_fixture.{control}`)
		local image = app:state("shell_wallpaper_image")
		local plugin = app:state("shell_wallpaper_plugin")
		app:command("library_fixture.finish_keep")
		app:frames(2)
		expect(app:state("shell_wallpaper_image")).to_equal(image)
		expect(app:state("shell_wallpaper_plugin")).to_be(plugin)
		if image then
			expect(app:state("library_fixture_calls")).never.to_contain(`wallpaper.forget:{image.path}`)
		end
		expect(app:error()).to_be_nil()
	end
end)

test("Wallpaper library: a stale import never deletes the current managed image", function()
	local app = gallery()
	app:set_state("library_fixture_keep_mode", "pending")
	app:click('role:button "Choose First moon"')
	app:set_state("library_fixture_keep_mode", "ok")
	app:click('role:button "Choose First moon"')
	app:command("library_fixture.finish_keep")
	app:frames(2)
	expect(app:state("shell_wallpaper_image").path).to_be("/managed/one.png")
	expect(app:state("library_fixture_calls")).never.to_contain("wallpaper.forget:/managed/one.png")
	expect(app:error()).to_be_nil()
end)

test("Wallpaper library: refresh updates rows in place and shows scan errors", function()
	local app = gallery()
	local before = button_node(app, "First moon")
	expect(before).never.to_be("")
	app:set_state("library_fixture_entries", {
		{ path = "/test/one.png", thumbnail = "library-test.png", title = "First moon", credit = "New credit" },
		{ path = "/test/three.png", thumbnail = "library-test.png", title = "Third moon" },
	})
	app:click('role:button "Refresh"')
	app:frames(5)
	expect(button_node(app, "First moon")).to_be(before)
	expect(app:has('"New credit"')).to_be(true)
	expect(app:has('role:button "Choose Second moon"')).to_be(false)
	expect(app:has('role:button "Choose Third moon"')).to_be(true)
	app:set_state("library_fixture_scan_mode", "pending")
	app:click('role:button "Refresh"')
	app:frames(5)
	expect(app:has('"Loading wallpapers…"')).to_be(true)
	app:command("library_fixture.fail_scan")
	app:frames(5)
	expect(app:has('"Unable to load the wallpaper folder."')).to_be(true)
	expect(app:error()).to_be_nil()
end)

test("Wallpaper library: failed import keeps the previous choice and shows the error", function()
	local app = gallery()
	app:click('role:button "Choose First moon"')
	app:frames(5)
	app:set_state("library_fixture_keep_mode", "fail")
	app:click('role:button "Choose Second moon"')
	app:frames(5)
	expect(app:state("shell_wallpaper_image").source).to_be("/test/one.png")
	expect(app:count("#wallpaper-library-selected")).to_be(1)
	expect(app:has('"That picture can\'t be shown. Choose a PNG or JPEG."')).to_be(true)
	expect(app:error()).to_be_nil()
end)
