from django.conf.urls import url, include
from django.contrib.auth.models import User
from rest_framework import routers, serializers, viewsets

from .models import Person, Address, Email, NationalID, Phone, Username


class PersonSerializer(serializers.HyperlinkedModelSerializer):
    class Meta:
        model = Person
        fields = ['first_name', 'middle_name', 'last_name', 'dob']


class AddressSerializer(serializers.HyperlinkedModelSerializer):
    class Meta:
        model = Address
        fields = ['name', 'address', 'city', 'state', 'zipcode', 'created', 'updated']


class EmailSerializer(serializers.HyperlinkedModelSerializer):
    class Meta:
        model = Email
        fields = ['address', 'created', 'updated']


class NationalIDSerializer(serializers.HyperlinkedModelSerializer):
    class Meta:
        model = NationalID
        fields = ['type', 'value', 'created', 'updated']


class PhoneSerializer(serializers.HyperlinkedModelSerializer):
    class Meta:
        model = Phone
        fields = ['type', 'number', 'created', 'updated']


class UsernameSerializer(serializers.HyperlinkedModelSerializer):
    class Meta:
        model = Username
        fields = ['name', 'created', 'updated']
