import { expect, it } from 'vitest'
import { allowCommand, holdOptions, logParams, logRows, toLog } from './logs'

it('keeps the settings of a check the same when nobody changes them', () => {
  for (const params of [
    { part: 'log', path: '/var/log/app.log', warning: ['error'] },
    { part: 'log', path: 'D:\\Logs\\*.log', critical: ['disk*full', 'panic'], ignore: ['0 errors'], hold: 86_400 },
  ])
    expect(logParams(toLog(params))).toEqual(params)
  expect(logParams({ ...toLog(), path: ' /a.log ', warning: 'error\n\n  time*out ' })).toEqual({ part: 'log', path: '/a.log', warning: ['error', 'time*out'] })
  expect(logRows({ part: 'log', path: '/a.log', warning: ['error', 'fail'] })).toEqual([
    ['File', '/a.log'],
    ['Warning when a line has', 'error, fail'],
    ['A problem for', '1 h'],
  ])
  expect(holdOptions(1200).map((o) => o.value)).toEqual(['900', '1200', '3600', '14400', '86400', '604800'])
})

it('says what to run on the server', () => {
  expect(allowCommand('')).toBe('sudo sentinel-agent logs allow /var/log')
  expect(allowCommand('/var/log/nginx/error.log')).toBe('sudo sentinel-agent logs allow /var/log/nginx')
  expect(allowCommand("/srv/it's here/*.log")).toBe(`sudo sentinel-agent logs allow '/srv/it'\\''s here'`)
  expect(allowCommand('D:\\App\\Logs\\*.log')).toBe(`& 'C:\\Program Files\\Sentinel Agent\\sentinel-agent.exe' logs allow 'D:\\App\\Logs\\'`)
})
