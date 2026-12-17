local function open(): any
	local app = mount("personal_settings_search_fixture.luau")
	app:command("fixture.personal_search.english")
	app:resize(1200, 900)
	app:frames(30)
	app:command("settings_stub.sign_in")
	app:command("shell.settings")
	app:frames(20)
	return app
end

local cases = {
	{ "wallpaper folder", "壁纸文件夹", "Wallpaper folder", "appearance", "wallpaper_folder" },
	{ "wallpaper gallery", "壁纸图库", "Wallpaper library", "appearance", "wallpaper_library" },
	{ "wallpaper refresh", "刷新", "Refresh", "appearance", "wallpaper_refresh" },
	{ "live cloud updates", "实时云图更新", "Live cloud updates", "appearance", "ascii_earth_live" },
	{ "ASCII Earth", "地球", "ASCII Earth", "appearance", "ascii_earth" },
	{ "Lunar Graphite", "石墨", "Lunar Graphite", "appearance", "lunar_graphite" },
	{ "screenshot", "截图", "Capture Appshots", "appshots", "enabled" },
	{ "global shortcut", "全局快捷键", "Global shortcut", "appshots", "shortcut" },
	{ "screen recording", "窗口截取", "Window capture", "appshots", "capture" },
	{ "accessibility", "应用文本", "Application text", "appshots", "text" },
	{ "capture sound", "截取声音", "Capture sound", "appshots", "sound" },
	{ "destination", "目标位置", "Destination", "appshots", "destination" },
	{ "get beta updates", "获取测试版更新", "Get beta updates", "about", "beta" },
	{ "check for updates", "检查更新", "Check for updates", "about", "updates" },
}

test("personal settings search finds and reveals English and Chinese terms", function()
	for _, item in cases do
		for _, query in { item[1], item[2] } do
			local app = open()
			app:fill('#settings-nav >> #settings-search', query)
			app:frames(10)
			if not app:has(`#settings-search-results >> role:option "{item[3]}"`) then error(`query {query} state {app:state("settings_search_query")}: {app:tree("#settings-search-results")}`) end
			app:click(`#settings-search-results >> role:option "{item[3]}"`)
			app:frames(10)
			expect(app:state("shell_route_path")).to_be(`/settings/{item[4]}`)
			expect(app:state("settings_search_lit")).to_be(item[5])
			expect(app:has(`#settings-page >> #setting-{item[5]}`)).to_be(true)
		end
	end
end)

test("personal settings search opens statistics", function()
	for _, query in { "statistics", "统计" } do
		local app = open()
		app:fill('#settings-nav >> #settings-search', query)
		app:frames(10)
		app:click('#settings-search-results >> role:option "Statistics"')
		app:frames(10)
		expect(app:state("shell_route_path")).to_be("/statistics")
	end
end)


test("personal settings search follows the Chinese locale and retains English terms", function()
	local app = open()
	app:click('#settings-page >> role:button "Language"')
	app:frames(10)
	app:click('role:menuitem "简体中文"')
	app:frames(10)
	app:fill('#settings-nav >> #settings-search', "wallpaper folder")
	app:frames(10)
	expect(app:has('#settings-search-results >> role:option "壁纸文件夹"')).to_be(true)
	app:click('#settings-search-results >> role:option "壁纸文件夹"')
	app:frames(10)
	expect(app:state("settings_search_lit")).to_be("wallpaper_folder")
	expect(app:has('#settings-page >> #setting-wallpaper_folder')).to_be(true)
end)


test("Lunar Graphite search reveals a theme picker containing the palette", function()
	local app = open()
	app:fill('#settings-nav >> #settings-search', "Lunar Graphite")
	app:frames(10)
	app:click('#settings-search-results >> role:option "Lunar Graphite"')
	app:frames(10)
	expect(app:has('#setting-lunar_graphite >> role:button "Light theme"')).to_be(true)
	app:click('#setting-lunar_graphite >> role:button "Light theme"')
	app:frames(10)
	expect(app:has('role:menuitem "Lunar Graphite"')).to_be(true)
end)

test("Appshots and update searches retain English and Chinese in Chinese locale", function()
	local checks = {
		{ "capture appshots", "截取 Appshots", "appshots", "enabled" },
		{ "capture sound", "截取声音", "appshots", "sound" },
		{ "global shortcut", "全局快捷键", "appshots", "shortcut" },
		{ "destination", "目标位置", "appshots", "destination" },
		{ "window capture", "窗口截取", "appshots", "capture" },
		{ "application text", "应用文本", "appshots", "text" },
		{ "check for updates", "检查更新", "about", "updates" },
		{ "get beta updates", "获取测试版更新", "about", "beta" },
	}
	for _, item in checks do
		for _, query in { item[1], item[2] } do
			local app = open()
			app:click('#settings-page >> role:button "Language"')
			app:frames(10)
			app:click('role:menuitem "简体中文"')
			app:frames(10)
			app:fill('#settings-nav >> #settings-search', query)
			app:frames(10)
			app:click(`#settings-search-results >> role:option "{item[2]}"`)
			app:frames(10)
			expect(app:state("shell_route_path")).to_be(`/settings/{item[3]}`)
			expect(app:state("settings_search_lit")).to_be(item[4])
			expect(app:has(`#settings-page >> #setting-{item[4]}`)).to_be(true)
		end
	end
end)
