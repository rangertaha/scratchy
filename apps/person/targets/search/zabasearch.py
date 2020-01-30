from splinter import Browser


def retrieve(url='https://www.zabasearch.com',
             firstname='',
             lastname='',

             hidden=True):
    executable_path = {
        'executable_path': '/usr/local/bin/chromedriver',
        'headless': hidden,
    }

    with Browser('chrome', **executable_path) as browser:
        browser.visit(url)

        browser.find_by_name('sname').first.fill('James Smith')

        button = browser.find_by_name('submit')
        button.click()


        # Print the current url
        print(browser.url)

        # Print the current browser title
        print(browser.title)

        # Print the current html source code
        print(browser.html)


        # browser.fill('q',
        #              'splinter - python acceptance testing for web applications')
        # # Find and click the 'search' button
        # button = browser.find_by_name('btnG')
        # # Interact with elements
        # button.click()
        # if browser.is_text_present('splinter.readthedocs.io'):
        #     print("Yes, the official website was found!")
        # else:
        #     print(
        #         "No, it wasn't found... We need to improve our SEO techniques")
    return {}



if '__main__' == __name__:
    retrieve(hidden=False)