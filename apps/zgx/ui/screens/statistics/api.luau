local M = {}

function M.request(action: string): any
	return ui.call(action, nil)
end

return M
