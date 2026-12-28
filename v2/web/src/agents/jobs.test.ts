import { expect, it } from 'vitest'
import type { DeviceValue } from '../devices/ports'
import { jobParams, jobRows, jobText, jobsOf, toJob } from './jobs'

const value = (metric: string, instance: string, is: Partial<DeviceValue>) => ({ metric, instance, label: '', unit: '', value: null, text: null, ...is }) as DeviceValue

it('reads the jobs of a server', () => {
  const jobs = jobsOf([value('job_state', 'sync', { text: 'not run yet' }), value('job_state', 'backup', { text: 'failed, exit code 3' }), value('job_age', 'backup', { value: 25_200 }), value('service_state', 'cron', { text: 'running' })])
  expect(jobs.map(jobText)).toEqual(['Failed, exit code 3, began 7 h ago', 'Not run yet'])
})

it('keeps the settings of a check the same when nobody changes them', () => {
  for (const params of [
    { part: 'job', job: 'backup' },
    { part: 'job', job: 'backup', older_than: 93_600 },
  ])
    expect(jobParams(toJob(params))).toEqual(params)
  expect(jobRows({ part: 'job', job: 'backup', older_than: 93_600 })).toEqual([
    ['Job', 'backup'],
    ['Warning when it has not begun for', '1 day 2 h'],
  ])
})
