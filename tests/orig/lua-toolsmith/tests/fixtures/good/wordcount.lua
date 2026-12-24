-- wordcount: count words per line of stdin or files. usage: luajit wordcount.lua file...
local M = {}

function M.count(text)
  if type(text) ~= "string" then
    error("count: text must be a string")
  end
  local n = 0
  for _ in string.gmatch(text, "%S+") do
    n = n + 1
  end
  return n
end

return M
