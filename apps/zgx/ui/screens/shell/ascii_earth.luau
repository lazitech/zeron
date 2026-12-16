-- The homepage owns the animation lease. One request and one registered image;
-- slow workers/windows skip ticks instead of accumulating frames.
local appearance = require("@app/screens/shell/appearance")
local route = require("@app/screens/shell/route")
local motion = require("@ds/motion")
local host = require("@app/screens/settings/host")

local M = {}
M.source = ui.state("ascii_earth_source", nil :: any)
M.phase = ui.state("ascii_earth_phase", 0)

function M.shown(): boolean
	return appearance.earth_enabled:get() and route.current:get().name == "home"
end

function M.active(): boolean
	return M.shown() and ui.window.active:get() and ui.window.shown:get()
end

function M.source_text(): string
	local source = M.source:get()
	if not source or not source.retrievedAt then return ui.t("settings.appearance.earth.offline"):get() end
	local key = if source.bundled then "bundled_retrieved" else "retrieved"
	local label = ui.t(`settings.appearance.earth.{key}`, { time = source.retrievedAt }):get()
	if source.error then
		return ui.t("settings.appearance.earth.unavailable", { source = label }):get()
	elseif source.cacheError then
		return ui.t("settings.appearance.earth.cache_error", { source = label }):get()
	end
	return label
end

local Globe = ui.component(function(props: { width: any?, beside: any?, height: any? }): Node
	local src = ui.use_state("")
	local deadline = ui.use_state(nil :: { at: number, kind: string }?)
	-- Plain component state deliberately dies on reload, unlike keyed states.
	local generation, busy, refreshing = 0, false, false
	local leased = false
	local function schedule(kind: string, delay: number)
		deadline:set({ kind = kind, at = ui.now() + math.max(1, delay) })
	end
	local function request()
		if busy or not M.active() then return end
		busy = true
		local mine = generation
		local kind = ui.theme.kind()
		local ok, promise = pcall(host.call, "ascii_earth.frame", {
			phase = M.phase:peek(), light = kind == "light" or kind == "high-contrast-light",
			live = appearance.earth_live:peek(), active = true,
		})
		local function failed()
			if mine ~= generation then return end
			busy = false
			schedule("frame", 15 * 60 * 1000)
		end
		if not ok or not promise then failed(); return end
		promise:after(function(frame: any)
			if mine ~= generation then return end
			busy = false
			if not M.active() then return end
			if type(frame) == "table" then
				if frame.src then src:set(frame.src) end
				M.source:set(frame)
				schedule("cloud", frame.nextRefreshMs or 3 * 60 * 60 * 1000)
			else
				-- A previous generation may still own the host worker after reload.
				schedule("frame", 100)
			end
		end, failed)
	end
	local function refresh()
		if refreshing or not M.active() or not appearance.earth_live:peek() then return end
		refreshing = true
		local mine = generation
		local function failed()
			if mine ~= generation then return end
			refreshing = false
			schedule("cloud", 15 * 60 * 1000)
		end
		local ok, promise = pcall(host.call, "ascii_earth.refresh", { live = true, active = true })
		if not ok or not promise then failed(); return end
		promise:after(function(source: any)
			if mine ~= generation then return end
			refreshing = false
			if type(source) == "table" then
				M.source:set(source)
				schedule("cloud", source.nextRefreshMs or 3 * 60 * 60 * 1000)
				request()
			else
				schedule("cloud", 100)
			end
		end, failed)
	end

	ui.effect(function()
		local active = M.active()
		local reduced = motion.reduced()
		local _ = ui.theme.current:get(), appearance.earth_live:get()
		if not active and not leased then return end
		leased = active
		generation += 1
		busy, refreshing = false, false
		pcall(host.invoke, "ascii_earth.pause")
		if not active then return end
		request()
		if not reduced then
			local previous = ui.now()
			ui.every(100, function()
				local now = ui.now()
				M.phase:set((M.phase:peek() + (now - previous) / 120000) % 1)
				previous = now
				request()
			end)
		end
	end)
	ui.effect(function()
		local due = deadline:get()
		if not due or not M.active() then return end
		if due.kind == "cloud" and not appearance.earth_live:get() then return end
		-- Worker retries also apply to offline still frames after a reload.
		ui.after(math.max(1, due.at - ui.now()), if due.kind == "cloud" then refresh else request)
	end)
	ui.on_cleanup(function()
		generation += 1
		if leased then pcall(host.invoke, "ascii_earth.pause") end
	end)
	return ui.div {
		id = "ascii-earth-background", absolute = true, left = 0, top = 0,
		bottom = if props.height then nil else "50%",
		h = props.height,
		w = if props then props.width or "100%" else "100%",
		x = if props then props.beside else nil,
		pointer_events = "none", overflow = "hidden", p = "$space.4",
		opacity = motion.tween(ui.computed(function(): number return if M.shown() then 1 else 0 end), { duration = 320 }),
		ui.image {
			id = "ascii-earth-frame", src = src, w_full = true, h_full = true, fit = "contain", aria_hidden = true,
		},
	}
end)

function M.View(props: { width: any?, beside: any?, height: any? }): Node
	-- The disabled option owns no image or padded box. In particular it must
	-- introduce no layout warnings when the page shrinks behind an expanded panel.
	return ui.presence(function(): string return if appearance.earth_enabled:get() then "earth" else "none" end, function(kind: string): Node
		return if kind == "earth" then Globe(props) else ui.div { pointer_events = "none" }
	end, { absolute = true, left = 0, right = 0, top = 0, bottom = 0, pointer_events = "none" })
end

return M
