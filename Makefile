.ONESHELL:
.PHONY: help stop clean upload install ui scheduler flower worker all activate airflow build webserver python

VENV=.env
PWD=$(shell pwd)
BIN=$(PWD)/$(VENV)/bin
PIP=$(BIN)/pip
PYTHON=$(BIN)/python
INSTALL=$(PIP) install
ACTIVATE=. $(BIN)/activate

help:
	@grep -E '^[a-zA-Z_-]+:.*?## .*$$' $(MAKEFILE_LIST) | awk 'BEGIN {FS = ":.*?## "}; {printf "\033[36m%-10s\033[0m %s\n", $$1, $$2}'

install: ## Install project requirements
	sudo apt-get update
	sudo apt-get install -y build-essential python3.7 python3.7-dev libpq-dev libffi-dev git

python: ## Create Python3.7 virtual environment
	@python3.7 -m venv $(VENV)
	@$(ACTIVATE)
	@$(INSTALL) --upgrade pip
	@$(INSTALL) -r requirements.txt

build: install python airflow initdb ## Build project and initialize db
	@echo "Building..."

start: ## Start webserver
	$(ACTIVATE)
	python manage.py runserver

clean: ## Remove local files
	@rm -rf .env airflow.db logs airflow airflow.db

upload:  ## Upload to GCP project bucket
	@echo "Uploading..."

stop:
	@(shell for i in  $(ps aux | grep airflow | cut -f 4 -d" ");do  kill -9  $i &>/dev/null; done)
