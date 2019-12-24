from splinter import Browser


def Chrome(**kwargs):
    kwargs['executable_path'] = kwargs.get('executable_path', '/usr/local/bin/chromedriver')
    kwargs['headless'] = kwargs.get('headless', False)

    return Browser('chrome', **kwargs)
