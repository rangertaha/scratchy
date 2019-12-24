# Create your tasks here
from __future__ import absolute_import, unicode_literals
from celery import shared_task
from splinter import Browser

import time


@shared_task
def add(x, y):
    time.sleep(1000)
    return x + y


@shared_task
def mul(x, y):
    return x * y


@shared_task
def xsum(numbers):
    return sum(numbers)


@shared_task
def wget(url='http://www.google.com', hidden=True):
    executable_path = {'executable_path': '/usr/local/bin/chromedriver',
        'headless': hidden, }

    with Browser('chrome', **executable_path) as browser:
        browser.visit(url)
        browser.fill('q',
                     'splinter - python acceptance testing for web applications')
        # Find and click the 'search' button
        button = browser.find_by_name('btnG')
        # Interact with elements
        button.click()
        if browser.is_text_present('splinter.readthedocs.io'):
            print("Yes, the official website was found!")
        else:
            print(
                "No, it wasn't found... We need to improve our SEO techniques")
    return xsum(1,2)

