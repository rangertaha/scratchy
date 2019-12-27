# Scratchy


![Scratchy](docs/scratchy.jpeg)

I am a tool that can help you monitor and remove your personal information from various web sites. 

## Features

* Restfull API for web frontend
* Modular and extensible architecture for adding new features
* Admin backend
    * Administering users, groups, permissions and credentials
    * Create, retrieve, update, and delete database objects
* Web automation and orchestration tasks
    * Easy to troubleshoot issues
    * Track task execution and state
    * Unit tests for tasks
* User scalability
    
    
## Prerequisites

* *Python3* This application is writen in Python 
* Redis Server* is used to scale the backend task workers
* Chrome & Chrome web driver


## Setup

### Python
Clone repo locally and change into the top level directory
```bash
git clone git@github.com:rangertaha/scratchy.git
cd scratchy
```

Setup local Python3 virtual environment in `.env` directory
```bash
python3 -m venv .env
```

Activate the virtual environment and install required packages
```bash
source .env/bin/activate
pip install -r requirements.txt
```


### Redis

### Web Driver



## Local Execution

To run the application do the following:
```bash
python manage.py runserver
```
* [API](http://127.0.0.1:8000) swagger docs
* [Admin UI](http://127.0.0.1:8000/admin) 
    * Username: admin
    * Password: admin

## Tooling

To view the list of available commands:
```bash
python manage.py
```








## Considerations
* Web Automation
    * Number of requests per domain
    * Dynamic delay between requests
    * Number of requests per IP
    * User verification
    * Storing scraped records for orchestration and caching.
    * UI driven web automation task definition
        * Allow python backend execute tasks
        * Allow web browser extension to execute tasks

    
    